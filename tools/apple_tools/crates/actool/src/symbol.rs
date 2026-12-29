//! Symbol sets: custom SF Symbols templates, as Xcode compiles them
//! (docs/clean-room/actool.md "Symbol sets"). Xcode stores each of the
//! template's glyphs (a weight at a size) again as a small SVG of its own,
//! with its metrics, and draws the Regular-M one with CoreGraphics into a
//! bitmap per size and scale. This actool writes the SVG and metrics as
//! Xcode does and draws the bitmaps as crate::vector draws an SVG's; a glyph
//! with something there it doesn't draw exactly is compiled only relaxed
//! (`--config=relax_actool_vector`).

use crate::car::{self, Facet, Rendition};
use crate::imageset::SymbolBitmap;
use std::path::PathBuf;

/// The glyph a template's paths make: its SVG as Xcode stores it, its
/// size in points at the medium size and its depth below the baseline.
struct Glyph {
    /// Its weight and size attributes (1 to 9, Ultralight to Black; 1 to
    /// 3, small to large).
    weight: u16,
    size: u16,
    svg: String,
    /// The same with the template's own numbers, unrounded: what Xcode's
    /// bitmaps are drawn from.
    drawn: Vec<Layer>,
    /// The same as one path of them all, or one of each monochrome layer, to be
    /// filled by the nonzero rule.
    drawn_as_one: Vec<Layer>,
    /// Whether an arc of it is rotated.
    turned: bool,
    /// Whether its size or place is written with a last digit that is a tie.
    tied: bool,
    /// Whether one of its paths is of rectangles alone.
    rectangles: bool,
    /// Whether one of them has a stroke along a curve.
    curved_stroke: bool,
    width: f64,
    height: f64,
    /// Its lowest point's depth below its size's Baseline guide, in points
    /// at the medium size.
    depth: f64,
    /// Its size's distance from baseline to capline, in template units.
    cap_height: f64,
    /// Its left and right margins, in template units.
    margins: Option<[f64; 2]>,
    /// Where it starts and ends across the template.
    across: [f64; 2],
    /// The template's version, 0 where it doesn't say.
    version: f64,
    /// Whether its template has the three masters Xcode interpolates between:
    /// it then draws every glyph as it does those it interpolates.
    master: bool,
    /// How many times as large its usual margins are.
    enlarged: f64,
    /// Whether Xcode only draws it, from the masters (`between`).
    derived: bool,
    /// The kinds of layers the template's classes name.
    layers: u32,
}

/// What a glyph's bitmap is drawn from, one over another.
#[derive(Clone)]
struct Layer {
    svg: String,
    /// The opacity it leaves of itself where it takes away what's behind it, and
    /// None where it doesn't.
    clears: Option<f64>,
}

/// A platform's glyph sizes: its scales, the point sizes its bitmaps are
/// drawn at and which of them is the medium one, and what a point size
/// measures in points. watchOS's 17 is 16.08778 points: its glyphs' size,
/// cap height and metrics agree on it to eight digits (a probe and two of the
/// surveyed apps' catalogs).
struct Sizes {
    scales: &'static [u32],
    points: &'static [u32],
    medium: usize,
    measure: f64,
}

fn sizes(platform: &str) -> Option<Sizes> {
    match platform {
        "ios" => Some(Sizes { scales: &[1, 2, 3], points: &[15, 17, 20], medium: 1, measure: 1.0 }),
        "macosx" => Some(Sizes { scales: &[1, 2], points: &[11, 13, 17], medium: 1, measure: 1.0 }),
        "watch" => Some(Sizes { scales: &[2], points: &[17], medium: 0, measure: 0.94634 }),
        _ => None,
    }
}

/// The deployment attribute of a symbol's renditions, and its bitmaps'
/// weight (regular) and size (medium), on every platform and deployment
/// target probed (iOS 13 to 18, macOS 14).
const DEPLOYMENT: u16 = 5;
const WEIGHT_REGULAR: u16 = 4;
const SIZE_SMALL: u16 = 1;
const SIZE_MEDIUM: u16 = 2;
const SIZE_LARGE: u16 = 3;

/// The least width and height in points, at the medium size, of a glyph Xcode
/// draws: the bitmaps of a thinner one are empty at every size and scale. In
/// 1,316 compiles of random glyphs those up to 0.9997 points were empty and
/// those from 1.0010 on drawn.
const THINNEST: f64 = 1.0;

/// The template's weights, by the glyph weight attribute's value less one.
const WEIGHTS: [&str; 9] = ["Ultralight", "Thin", "Light", "Regular", "Medium", "Semibold", "Bold", "Heavy", "Black"];

/// The template's sizes (the glyph size attribute's value less one).
const SIZES: [&str; 3] = ["S", "M", "L"];

/// The height of capitals for a font size of one, by which the medium size's
/// guides give the template's: between 0.70458 and 0.70459 (guides made for
/// sizes near 99.5, 100.5, 300.5 and 1000.5).
const CAP_HEIGHT: f64 = 0.704585;
const PART_GLYPH: u16 = 59;
const LAYOUT_GLYPH: u16 = 1017;

/// Symbol sets, each its facet, its glyph's rendition and its bitmaps.
pub fn compile(sets: &[(String, PathBuf)], platform: &str, relax_vector: bool, identifier: impl Fn(&str) -> u16) -> Result<(Vec<Facet>, Vec<Rendition>, Vec<SymbolBitmap>), String> {
    let mut facets = Vec::new();
    let mut renditions = Vec::new();
    let mut bitmaps = Vec::new();
    for (name, dir) in sets {
        let Some(Sizes { scales, points, medium: medium_index, measure }) = sizes(platform) else {
            return Err(format!("{}: symbol sets for this platform are not supported by this actool", dir.display()));
        };
        let contents = crate::read_json(&dir.join("Contents.json"))?;
        for key in contents.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()).unwrap_or_default() {
            if !["info", "symbols", "properties"].contains(&key.as_str()) {
                return Err(format!("{}: the {key} key of a symbol set is not supported by this actool", dir.display()));
            }
        }
        // What the symbol is to be drawn as unless its view says. (Xcode takes any
        // other word for none.)
        let properties = &contents["properties"];
        let intent = match properties["symbol-rendering-intent"].as_str() {
            _ if properties.is_null() || properties.as_object().is_some_and(|o| o.is_empty()) => 0,
            Some(intent) if properties.as_object().is_some_and(|o| o.len() == 1) => ["template", "multicolor", "hierarchical", "palette"].iter().position(|i| *i == intent).map_or(0, |i| i as u32 + 1),
            _ => return Err(format!("{}: properties of a symbol set other than its symbol-rendering-intent are not supported by this actool", dir.display())),
        };
        let listed: Vec<&serde_json::Value> = contents["symbols"].as_array().into_iter().flatten().filter(|e| !e["filename"].is_null()).collect();
        let [entry] = listed.as_slice() else {
            return Err(format!("{}: a symbol set of more than one symbol is not supported by this actool", dir.display()));
        };
        if entry.as_object().is_some_and(|o| o.keys().any(|k| !["filename", "idiom"].contains(&k.as_str()))) || entry["idiom"] != "universal" {
            return Err(format!("{}: a symbol other than a universal one is not supported by this actool", dir.display()));
        }
        let filename = entry["filename"].as_str().expect("checked");
        let path = dir.join(filename);
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let text = std::str::from_utf8(&bytes).map_err(|_| format!("{}: not UTF-8", path.display()))?;
        let medium = points[medium_index] as f64;
        let (glyphs, em) = glyphs(text, medium * measure).map_err(|e| format!("{}: {e}", path.display()))?;
        let id = identifier(name);
        facets.push(Facet { name: name.clone(), attrs: vec![(car::ATTR_ELEMENT, car::ELEMENT_ICON), (car::ATTR_PART, car::PART_IMAGE), (car::ATTR_IDENTIFIER, id), (car::ATTR_DEPLOYMENT, DEPLOYMENT)] });
        let glyph_attrs = |part: u16, weight: u16, size: u16| vec![(car::ATTR_GLYPH_WEIGHT, weight), (car::ATTR_GLYPH_SIZE, size), (car::ATTR_DEPLOYMENT, DEPLOYMENT), (car::ATTR_IDENTIFIER, id), (car::ATTR_ELEMENT, car::ELEMENT_ICON), (car::ATTR_PART, part)];
        if glyphs.iter().any(|g| g.turned) && !relax_vector {
            return Err(format!("{}: the size of a glyph with a rotated arc isn't known to its last digit; --config=relax_actool_vector accepts it", path.display()));
        }
        // Each glyph is stored as it is, none interpolated; only Regular-M's
        // lists the platform's point sizes, and only it is drawn, but on macOS
        // Regular-L's, too, where there is one (44 catalogs of ours of one to 27
        // glyphs).
        let is_drawn = |g: &Glyph| g.weight == WEIGHT_REGULAR && (g.size == SIZE_MEDIUM || g.size == SIZE_LARGE && platform == "macosx");
        // (Regular-S's metrics list the sizes of what is drawn from it.)
        let between = glyphs.iter().any(|g| g.derived && is_drawn(g));
        let sized = |g: &Glyph| is_drawn(g) || between && (g.weight, g.size) == (WEIGHT_REGULAR, SIZE_SMALL);
        for glyph in glyphs.iter().filter(|g| !g.derived) {
            let mut attrs = glyph_attrs(PART_GLYPH, glyph.weight, glyph.size);
            attrs.push((car::ATTR_SCALE, 1));
            let regular = sized(glyph);
            renditions.push(Rendition { attrs, csi: glyph_csi(filename, glyph, points[medium_index], measure, em, if regular { points } else { &[] }, intent) });
        }
        let mut unsure = crate::vector::GlyphDoubts::default();
        let mut accepted = false;
        // (Regular-M's first, wherever it is in the template.)
        let mut order: Vec<&Glyph> = glyphs.iter().filter(|g| is_drawn(g)).collect();
        order.sort_by_key(|g| g.size);
        for (glyph, &scale) in order.into_iter().flat_map(|g| scales.iter().map(move |s| (g, s))) {
            for (size, &pt) in points.iter().enumerate() {
                // Its view box's side times (point size × scale) / medium,
                // rounded up, in doubles and in that order (45 of 45 sizes
                // of three glyphs, where an exact product rounds either way).
                let k = (pt * scale) as f64 / medium;
                let pixels = |v: f64| (v * k).ceil() as u32;
                let (w, h) = (pixels(glyph.width), pixels(glyph.height));
                let layers = glyph.drawn.iter().map(|layer| {
                    let drawn = crate::vector::render_glyph(layer.svg.as_bytes(), (glyph.width, glyph.height), k, (w, h), !glyph.master, &mut unsure);
                    drawn.map_err(|e| format!("{}: {e}", path.display())).map(|(image, exact)| (layer.clears, image, exact))
                });
                let (mut image, mut exact) = (crate::image::Rgba { width: w as usize, height: h as usize, data: vec![0; (w * h * 4) as usize] }, true);
                for layer in layers {
                    let (clears, over, known) = layer?;
                    exact &= known;
                    for (below, above) in image.data.chunks_exact_mut(4).zip(over.data.chunks_exact(4)) {
                        let left = ((below[3] as u32 * (255 - above[3] as u32) + 127) / 255) as u8;
                        below[3] = left + clears.map_or(above[3], |own| ((above[3] as u32 * (own * 255.0).round() as u32 + 127) / 255) as u8);
                    }
                }
                if glyph.width.min(glyph.height) < THINNEST && !glyph.master {
                    image.data.fill(0);
                    exact = true;
                }
                if !exact && !relax_vector {
                    return Err(format!("{}: its glyph has shapes this actool isn't known to draw as CoreGraphics does (strokes along some curves, for one); --config=relax_actool_vector accepts its own drawing", path.display()));
                }
                accepted |= !exact;
                let mut attrs = glyph_attrs(car::PART_IMAGE, WEIGHT_REGULAR, glyph.size);
                attrs.push((car::ATTR_SCALE, scale as u16));
                if size > 0 {
                    attrs.push((car::ATTR_DIMENSION2, size as u16));
                }
                bitmaps.push(SymbolBitmap { scale, identifier: id, attrs, deployment: DEPLOYMENT, filename: filename.to_string(), image });
            }
        }
        if accepted {
            crate::threads::say(format!("warning: {}: the symbol {name:?} is drawn by this actool, which isn't known to draw it as Xcode does: it may differ from Xcode's, by how much isn't known", path.display()));
            continue;
        }
        // What strict mode accepts without being sure of it.
        let doubts: Vec<&str> = [
            (glyphs.iter().any(|g| g.turned), "the last digit of the size of a glyph with a rotated arc"),
            (glyphs.iter().any(|g| g.tied && !g.derived), "the last digit of a size or position halfway between two numbers of six digits"),
            (glyphs.iter().any(|g| is_drawn(g) && g.rectangles), "a corner or edge pixel of a rectangle, by one step of 255"),
            (glyphs.iter().any(|g| is_drawn(g) && !g.master && g.curved_stroke), "a pixel of a stroke along a curve, by one step of 255"),
            (unsure.on_edge, "a pixel beside a point on the edge of its box, by a step or two of 255"),
            (unsure.level, "a pixel along a nearly level edge, by one step of 255"),
        ]
        .into_iter()
        .filter_map(|(doubt, what)| doubt.then_some(what))
        .collect();
        if !doubts.is_empty() {
            crate::in_doubt_unless(relax_vector, &format!("{}: the symbol {name:?} may differ from Xcode's in {}", path.display(), doubts.join(", and in ")))?;
        }
    }
    Ok((facets, renditions, bitmaps))
}

/// The glyph rendition (layout 1017, part 59): flags 4, scale 100, `SVG `,
/// the composition, 0x3ee, its metrics (0x3fa) and 0x3fb, then the SVG as
/// a vector image's is stored (LZFSE-compressed when smaller). `points`:
/// the platform's point sizes, which Regular-M's metrics list.
fn glyph_csi(name: &str, glyph: &Glyph, medium_size: u32, measure: f64, em: f64, points: &[u32], intent: u32) -> Vec<u8> {
    let medium = medium_size as f64 * measure;
    let s = medium / em;
    let mut t = Vec::new();
    let tlv = |t: &mut Vec<u8>, kind: u32, data: &[u8]| {
        t.extend_from_slice(&kind.to_le_bytes());
        t.extend_from_slice(&(data.len() as u32).to_le_bytes());
        t.extend_from_slice(data);
    };
    let mut composition = 0u32.to_le_bytes().to_vec();
    composition.extend_from_slice(&1.0f32.to_le_bytes());
    tlv(&mut t, 0x3ec, &composition);
    tlv(&mut t, 0x3ee, &1u32.to_le_bytes());
    // Three sizes, the medium point size; the glyph's depth below the
    // baseline, its size's cap height (its guides'), the template's
    // version, then for each side its margin and 35/512 of the point size, which stands
    // for a width where there are no such guides; then the number of point sizes
    // listed and each one's (Regular-M's alone; probes of iOS's and
    // macOS's).
    let mut m = Vec::new();
    for v in [if glyph.master { 7u32 } else { 3 }, medium_size] {
        m.extend_from_slice(&v.to_le_bytes());
    }
    let usual = medium * 35.0 / 512.0;
    let [left, right] = glyph.margins.map_or([usual; 2], |m| m.map(|v| v * s));
    let enlarged = usual * glyph.enlarged;
    for v in [glyph.depth, glyph.cap_height * s, glyph.version, left, enlarged, right, enlarged] {
        m.extend_from_slice(&(v as f32).to_le_bytes());
    }
    m.extend_from_slice(&(points.len() as u32).to_le_bytes());
    for (k, p) in points.iter().enumerate() {
        m.extend_from_slice(&(k as u32).to_le_bytes());
        m.extend_from_slice(&p.to_le_bytes());
    }
    tlv(&mut t, 0x3fa, &m);
    let mut flags = Vec::new();
    for v in [1, intent, glyph.layers] {
        flags.extend_from_slice(&v.to_le_bytes());
    }
    tlv(&mut t, 0x3fb, &flags);
    let data = glyph.svg.as_bytes();
    let compressed = Some(lzfse::encode(data)).filter(|c| c.len() < data.len());
    let (flag, stored) = match &compressed {
        Some(c) => (1u32, c.as_slice()),
        None => (0, data),
    };
    let mut payload = b"DWAR".to_vec();
    payload.extend_from_slice(&flag.to_le_bytes());
    payload.extend_from_slice(&(stored.len() as u32).to_le_bytes());
    payload.extend_from_slice(stored);
    crate::icon::data_csi(name, LAYOUT_GLYPH, 4, 0, 100, b" GVS", &t, &payload)
}

/// The glyphs of a template, a group of paths for each weight and size it
/// has, Regular-M among them (Xcode requires it), for `medium` points, and the
/// template's font size: a unit is the one over the other for every size.
fn glyphs(text: &str, medium: f64) -> Result<(Vec<Glyph>, f64), String> {
    crate::xml::check_depth(text).map_err(|e| format!("an SVG that is {e}"))?;
    let doc = roxmltree::Document::parse_with_options(text, roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() }).map_err(|e| format!("not an SVG: {e}"))?;
    let group = |id: &str| doc.descendants().find(|n| n.has_tag_name("g") && n.attribute("id") == Some(id));
    let guides = group("Guides").ok_or("an SF Symbols template without guides is not supported by this actool")?;
    let sheet: String = doc.descendants().filter(|n| n.has_tag_name("style")).flat_map(|n| n.descendants()).filter_map(|t| if t.is_text() { t.text() } else { None }).collect();
    let symbols = group("Symbols").ok_or("an SF Symbols template without symbols is not supported by this actool")?;
    let mut late: Vec<bool> = doc.descendants().filter(|n| n.has_tag_name("style")).map(|n| n.range().start > symbols.range().start).collect();
    late.dedup();
    if late.len() > 1 {
        return Err(Sheet::UNKNOWN.into());
    }
    let sheet = Sheet::new(&sheet, late == [true])?;
    let (mut baselines, mut cap_heights) = ([0.0; 3], [0.0; 3]);
    for (i, size) in SIZES.iter().enumerate() {
        let level = |name: &str| guide(guides, &format!("{name}-{size}"), &sheet);
        match (level("Baseline"), level("Capline")) {
            // (From one upper edge to the other.)
            (Some((b, below)), Some((c, above))) if b - below > c - above => (baselines[i], cap_heights[i]) = (b, b - below - (c - above)),
            _ => return Err(format!("an SF Symbols template whose {size} guides aren't level lines is not supported by this actool")),
        }
    }
    let em = cap_heights[SIZE_MEDIUM as usize - 1] / CAP_HEIGHT;
    // (Where the constant's next digit decides it.)
    if ((em - em.floor()) - 0.5).abs() < 1e-5 * em || em < 1.0 {
        return Err("an SF Symbols template whose M guides are between two font sizes is not supported by this actool".into());
    }
    let (em, scale) = (em.round(), medium / em.round());
    if let Some(name) = symbols.ancestors().find_map(above) {
        return Err(format!("an SF Symbols template with a {name} above its glyphs is not supported by this actool"));
    }
    // (Of two elements with a glyph's `id` Xcode takes the first, wherever it is.)
    let of_glyph = |id: &str| id.split_once('-').is_some_and(|(w, s)| WEIGHTS.contains(&w) && SIZES.contains(&s));
    if doc.descendants().any(|n| n.attribute("id").is_some_and(of_glyph) && n.parent() != Some(symbols)) {
        return Err("an SF Symbols template with a glyph's id beside its symbols is not supported by this actool".into());
    }
    // (A class's rule there gives all they hold a stroke, or hides one, and is stored
    // in some templates and not in others.)
    let holds = |n: &roxmltree::Node| *n == symbols || n.descendants().skip(1).any(|d| ["Symbols", "Guides"].contains(&d.attribute("id").unwrap_or(""))) || n.attribute("id") == Some("Guides");
    if doc.descendants().filter(holds).filter_map(|n| n.attribute("class")).flat_map(|c| c.split(' ')).any(|c| sheet.rules.contains_key(c)) {
        return Err("an SF Symbols template with a class with a rule above its glyphs or guides is not supported by this actool".into());
    }
    let version = version(&doc)?;
    let classes: std::collections::BTreeSet<&str> = symbols.descendants().filter_map(|n| n.attribute("class")).flat_map(|c| c.split(' ')).collect();
    // Whatever has the class counts, a guide or a note, too; not everywhere, though,
    // for what's in `<defs>`, after the symbols or `Notes` itself.
    let odd = |n: &roxmltree::Node| n.ancestors().any(|a| a.has_tag_name("defs")) || n.range().start >= symbols.range().end || n.attribute("id") == Some("Notes");
    let (rare, used): (Vec<_>, Vec<_>) = doc.descendants().filter(|n| n.has_attribute("class")).partition(odd);
    let named = |nodes: &[roxmltree::Node<'_, '_>]| nodes.iter().filter_map(|n| n.attribute("class")).flat_map(|c| c.split(' ')).map(String::from).collect::<std::collections::BTreeSet<_>>();
    let (rare, used) = (named(&rare), named(&used));
    if rare.difference(&used).any(|c| c.contains("-") || sheet.rules.contains_key(&c[..])) {
        return Err("an SF Symbols template with classes beside its guides and symbols is not supported by this actool".into());
    }
    // (A class matches a rule of the same case alone, but of two such rules Xcode
    // makes one.)
    if used.iter().any(|c| !sheet.rules.contains_key(&c[..]) && sheet.rules.keys().any(|k| k.eq_ignore_ascii_case(c))) {
        return Err(Sheet::UNKNOWN.into());
    }
    if version >= 4.0 && used.iter().any(|c| c.starts_with(MONOCHROME) && !classes.contains(&c[..])) {
        return Err("an SF Symbols template with classes for monochrome layers its symbols don't have is not supported by this actool".into());
    }
    let rules = sheet.written(&used.iter().map(String::as_str).collect())?;
    let layers = if version >= 3.0 { ["multicolor-", "hierarchical-"].iter().zip([1, 2]).filter(|(kind, _)| used.iter().any(|c| c.starts_with(*kind))).map(|(_, flag)| flag).sum() } else { 0 };
    // From version 4 on a glyph is drawn whole once for each class of a
    // monochrome layer the template names, which shows in its edges.
    let times = (version >= 4.0).then(|| classes.iter().filter(|c| c.starts_with(MONOCHROME)).count().max(1));
    let (mut glyphs, mut ids) = (Vec::new(), Vec::new());
    for node in symbols.children().filter(|n| n.is_element()) {
        let id = node.attribute("id").unwrap_or("");
        let parsed = id.split_once('-').and_then(|(w, s)| Some((WEIGHTS.iter().position(|&x| x == w)? as u16 + 1, SIZES.iter().position(|&x| x == s)? as u16 + 1)));
        let Some((weight, size)) = parsed.filter(|_| node.has_tag_name("g")) else {
            return Err(format!("an SF Symbols template's <{} id=\"{id}\"> other than a glyph of a weight and size is not supported by this actool", node.tag_name().name()));
        };
        if glyphs.iter().any(|g: &Glyph| (g.weight, g.size) == (weight, size)) {
            return Err(format!("an SF Symbols template with two {id} glyphs is not supported by this actool"));
        }
        ids.push(id);
        let mut glyph = glyph(node, weight, size, baselines[size as usize - 1], cap_heights[size as usize - 1], scale, &sheet, &rules, times)?;
        (glyph.version, glyph.layers) = (version, layers);
        glyphs.push(glyph);
    }
    let masters = ["Ultralight-S", "Regular-S", "Black-S"];
    if version >= 3.0 && masters.iter().all(|id| ids.contains(id)) {
        let of = |id: &str| symbols.children().find(|n| n.attribute("id") == Some(id)).expect("checked");
        let outlines = masters.map(|id| outlines(of(id)));
        let [Some(ultralight), Some(regular), Some(black)] = outlines else {
            return Err("an SF Symbols template whose glyphs Xcode interpolates between aren't of plain outlines is not supported by this actool".into());
        };
        if symbols.first_element_child().map_or(Ok(None), stroke_above)?.is_some() {
            return Err("an SF Symbols template with a stroke above glyphs Xcode interpolates between is not supported by this actool".into());
        }
        // (Of glyphs whose paths have other classes Xcode interpolates some and
        // not others.)
        let looks = |id: &str| of(id).children().filter(|n| n.is_element()).map(|n| Ok((n.attribute("class").unwrap_or(""), look(n, &sheet)?.stroke()))).collect::<Result<Vec<_>, String>>();
        let strokes = looks("Regular-S")?;
        if looks("Ultralight-S")? != strokes || looks("Black-S")? != strokes {
            return Err("an SF Symbols template of Ultralight-S, Regular-S and Black-S glyphs whose classes or strokes don't correspond is not supported by this actool".into());
        }
        let alike = |a: &[Outline], b: &[Outline]| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.0 == b.0);
        if !alike(&ultralight, &regular) || !alike(&black, &regular) {
            return Err("an SF Symbols template of Ultralight-S, Regular-S and Black-S glyphs whose outlines don't correspond is not supported by this actool".into());
        }
        // The guides probed: each master's own, with every other glyph's own or
        // none of theirs, or Regular-M's alone.
        let guided = |id: &str| ["left", "right"].iter().all(|side| guides.document().descendants().any(|n| n.attribute("id") == Some(&format!("{side}-margin-{id}"))));
        let guided: Vec<&str> = ids.iter().copied().filter(|id| guided(id)).collect();
        let own = masters.iter().all(|id| guided.contains(id));
        if !(own && [3, ids.len()].contains(&guided.len()) || guided == ["Regular-M"]) {
            return Err("an SF Symbols template of Ultralight-S, Regular-S and Black-S glyphs without margin guides for each is not supported by this actool".into());
        }
        let boxes: Vec<(&str, [f64; 2])> = ids.iter().copied().zip(glyphs.iter().map(|g: &Glyph| g.across)).collect();
        let of_masters = if own { masters.iter().map(|id| margins(guides, id, version, &boxes, &sheet)).collect::<Result<Vec<_>, _>>()? } else { Vec::new() };
        for (glyph, id) in glyphs.iter_mut().zip(&ids) {
            glyph.master = true;
            glyph.drawn = std::mem::take(&mut glyph.drawn_as_one);
            glyph.margins = if own && !guided.contains(id) {
                let shares = shares(glyph.weight, glyph.size);
                glyph.enlarged = SIZES_BESIDE[glyph.size as usize - 1].0;
                let at = |side: usize| shares.iter().zip(&of_masters).map(|(s, m)| s * m.expect("its own guides")[side]).sum();
                Some([at(0), at(1)])
            } else {
                margins(guides, id, version, &boxes, &sheet)?
            };
        }
        for size in [SIZE_MEDIUM, SIZE_LARGE].into_iter().filter(|s| !ids.contains(&["", "Regular-M", "Regular-L"][*s as usize - 1])) {
            let drawn = between(&regular, &ultralight, &strokes, shares(WEIGHT_REGULAR, size));
            let doc = roxmltree::Document::parse(&drawn).map_err(|e| format!("not an SVG: {e}"))?;
            let glyph = glyph(doc.root_element(), WEIGHT_REGULAR, size, 0.0, 0.0, scale, &sheet, "", times)?;
            glyphs.push(Glyph { derived: true, master: true, drawn: glyph.drawn_as_one.clone(), ..glyph });
        }
        return Ok((glyphs, em));
    }
    if !glyphs.iter().any(|g| g.weight == WEIGHT_REGULAR && g.size == SIZE_MEDIUM) {
        return Err("an SF Symbols template without a Regular-M glyph, which Xcode requires, is not supported by this actool".into());
    }
    let boxes: Vec<(&str, [f64; 2])> = ids.iter().copied().zip(glyphs.iter().map(|g: &Glyph| g.across)).collect();
    for (glyph, id) in glyphs.iter_mut().zip(&ids) {
        glyph.margins = margins(guides, id, version, &boxes, &sheet)?;
    }
    Ok((glyphs, em))
}

/// What `node`, the group of a template's glyphs or something that is in, has
/// that isn't known to do nothing to them, but for a transform, which moves them,
/// and a stroke, which makes their boxes larger. (In a `style` a transform moves
/// them too, not always though, and is refused. Everything named here did
/// nothing in templates of versions 3 and 7, some of it in 2 as well: 214 compiles.)
fn above(node: roxmltree::Node) -> Option<String> {
    const NOTHING: [&str; 16] = ["id", "class", "data-name", "fill", "fill-opacity", "fill-rule", "clip-rule", "opacity", "display", "visibility", "color", "clip-path", "mask", "filter", "stroke-width", "stroke-linejoin"];
    const NOTHING_IN_STYLE: [&str; 5] = ["fill", "fill-rule", "opacity", "display", "enable-background"];
    const NOTHING_ON_ROOT: [&str; 9] = ["width", "height", "viewBox", "x", "y", "version", "preserveAspectRatio", "enable-background", "overflow"];
    let root = node.parent().is_some_and(|p| p.is_root());
    node.attributes().find_map(|a| {
        let nothing = match (a.namespace(), a.name()) {
            (Some("http://www.w3.org/XML/1998/namespace"), "space") => true,
            (Some("http://www.inkscape.org/namespaces/inkscape"), "version") | (Some("http://sodipodi.sourceforge.net/DTD/sodipodi-0.dtd"), "docname") => root,
            (Some(_), _) => false,
            (None, "stroke" | "transform") => true,
            (None, "style") => return a.value().split(';').map(|d| d.split(':').next().unwrap_or("").trim()).find(|name| !name.is_empty() && !NOTHING_IN_STYLE.contains(name)).map(|name| format!("style of {name}")),
            (None, name) => NOTHING.contains(&name) || root && NOTHING_ON_ROOT.contains(&name),
        };
        (!nothing).then(|| a.name().into())
    })
}

/// A path as Xcode takes it to interpolate: its commands, absolute, and their
/// points.
type Outline = (String, Vec<(f64, f64)>);

/// The outlines in `group`, in order; None where one isn't known to be
/// interpolated point by point (an arc, or a path in a group of its own, which
/// Xcode draws at another size).
fn outlines(group: roxmltree::Node) -> Option<Vec<Outline>> {
    use svgtypes::PathSegment as S;
    group
        .children()
        .filter(|n| n.is_element())
        .map(|n| {
            if !n.has_tag_name("path") {
                return None;
            }
            let mut out: Outline = (String::new(), Vec::new());
            let (mut at, mut start, mut handle) = ((0.0, 0.0), (0.0, 0.0), None);
            for segment in svgtypes::PathParser::from(n.attribute("d")?) {
                let segment = segment.ok()?;
                let from = |abs: bool, x: f64, y: f64| if abs { (x, y) } else { (at.0 + x, at.1 + y) };
                let mirrored = |kind: char| handle.filter(|h: &(char, (f64, f64))| h.0 == kind).map_or(at, |(_, h)| (2.0 * at.0 - h.0, 2.0 * at.1 - h.1));
                let (letter, points) = match segment {
                    S::MoveTo { abs, x, y } => ('M', vec![from(abs, x, y)]),
                    S::LineTo { abs, x, y } => ('L', vec![from(abs, x, y)]),
                    S::HorizontalLineTo { abs, x } => ('L', vec![(from(abs, x, 0.0).0, at.1)]),
                    S::VerticalLineTo { abs, y } => ('L', vec![(at.0, from(abs, 0.0, y).1)]),
                    S::CurveTo { abs, x1, y1, x2, y2, x, y } => ('C', vec![from(abs, x1, y1), from(abs, x2, y2), from(abs, x, y)]),
                    S::SmoothCurveTo { abs, x2, y2, x, y } => ('C', vec![mirrored('C'), from(abs, x2, y2), from(abs, x, y)]),
                    S::Quadratic { abs, x1, y1, x, y } => ('Q', vec![from(abs, x1, y1), from(abs, x, y)]),
                    S::SmoothQuadratic { abs, x, y } => ('Q', vec![mirrored('Q'), from(abs, x, y)]),
                    S::EllipticalArc { .. } => return None,
                    S::ClosePath { .. } => ('Z', Vec::new()),
                };
                handle = (points.len() > 1).then(|| (letter, points[points.len() - 2]));
                at = points.last().copied().unwrap_or(start);
                if letter == 'M' {
                    start = at;
                }
                out.0.push(letter);
                out.1.extend(points);
            }
            Some(out)
        })
        .collect()
}

/// For each size, how many times as large as the masters its glyphs are, and the
/// shares of Ultralight-S and Regular-S in its Ultralight, Regular and Black
/// (Black-S has what is left). They are from the margins Xcode interpolates for
/// a glyph beside the masters: those of 1e8 units that all but cancel give
/// them to 12 digits, which are those of fractions over 23, 31 and small factors
/// for Regular. Black-L isn't where Medium-L to Heavy-L point to (`BLACK_L`).
const SIZES_BESIDE: [(f64, [[f64; 2]; 3]); 3] = [
    (1.0, [[1.0, 0.0], [0.0, 1.0], [0.0, 0.0]]),
    (1.276, [[1.3627863415306, -0.0867863415306], [1.276 * (0.15579937 / 0.8556), 1.276 * (1.0 - 0.15579937 / 0.8556)], [-0.0062334424186, 0.1129001090852]]),
    (1.647, [[1.8699158466196, -0.2229158466196], [1.647 * (0.42526 / 1.15), 1.647 * (1.0 - 0.42526 / 1.15)], [-0.0263460336781, 0.4771793619781]]),
];

/// The shares of Ultralight-S and Regular-S in Black-L.
const BLACK_L: [f64; 2] = [0.0263460336781, 0.4244872946219];

/// How far each weight is from Regular to Ultralight or to Black.
const WEIGHTS_BESIDE: [f64; 9] = [1.0, 24.0 / 31.0, 1.0 / 3.0, 0.0, 0.18, 0.318, 0.5, 0.764, 1.0];

/// Heavy-S's instead.
const HEAVY_S: f64 = 1.0 - 0.22422 / 0.95;

/// The shares of Ultralight-S, Regular-S and Black-S in the glyph of a weight and
/// size that Xcode interpolates from them.
fn shares(weight: u16, size: u16) -> [f64; 3] {
    let (k, [ultralight, regular, black]) = SIZES_BESIDE[size as usize - 1];
    let far = if (weight, size) == (8, SIZE_SMALL) { HEAVY_S } else { WEIGHTS_BESIDE[weight as usize - 1] };
    let to = if weight < WEIGHT_REGULAR { ultralight } else { black };
    let [u, r] = if (weight, size) == (9, SIZE_LARGE) { BLACK_L } else { [0, 1].map(|i| regular[i] + far * (to[i] - regular[i])) };
    [u, r, k - u - r]
}

/// The glyph Xcode draws of a template's masters by their `shares` (Black-S has
/// none in Regular-M and Regular-L), all its paths filled as one, by the
/// nonzero rule whatever theirs is. It isn't
/// cut at its box, as a glyph of another template is (250 random templates of one
/// to three paths), and neither is a glyph beside the masters, which is drawn in the same way (240 more).
fn between(regular: &[Outline], ultralight: &[Outline], looks: &[(&str, f64)], shares: [f64; 3]) -> String {
    let k = shares[0] + shares[1];
    let share = shares[0] / k;
    let paths: String = regular
        .iter()
        .zip(ultralight)
        .zip(looks)
        .map(|((r, u), (class, stroke))| {
            let mut points = r.1.iter().zip(&u.1).map(|(r, u)| (k * (r.0 + share * (u.0 - r.0)), k * (r.1 + share * (u.1 - r.1))));
            let commands: String = r.0.chars().map(|c| {
                let n = match c { 'Z' => 0, 'C' => 3, 'Q' => 2, _ => 1 };
                let numbers: Vec<String> = points.by_ref().take(n).map(|(x, y)| format!("{x} {y}")).collect();
                format!("{c}{}", numbers.join(" "))
            }).collect();
            let stroke = if *stroke > 0.0 { format!(" stroke=\"black\" stroke-width=\"{:.9}\"", stroke * k) } else { String::new() };
            format!("<path class=\"{class}\" d=\"{commands}\"{stroke}/>")
        })
        .collect();
    format!("<g>{paths}</g>")
}

/// The template's version: what the whole text of the `<text>` of the id
/// `template-version` says, whichever groups it is in and whatever `<tspan>`s its
/// text is in, or 0 without one, or where the id is another element's (outlines
/// that a design tool made of the text, say): 128 templates of ours. The versions
/// are those the SF Symbols app has written, each probed.
fn version(doc: &roxmltree::Document) -> Result<f64, String> {
    let named: Vec<_> = doc.descendants().filter(|n| n.attribute("id") == Some("template-version")).collect();
    let [node] = named[..] else {
        return if named.is_empty() { Ok(0.0) } else { Err("an SF Symbols template with two versions is not supported by this actool".into()) };
    };
    if ["path", "rect", "g", "desc", "title", "tspan"].iter().any(|tag| node.has_tag_name(*tag)) {
        return Ok(0.0);
    }
    let placed = node.ancestors().skip(1).filter(|n| n.is_element()).all(|n| n.has_tag_name("svg") || n.has_tag_name("g") && !["Guides", "Symbols"].contains(&n.attribute("id").unwrap_or("")));
    let plain = node.descendants().skip(1).all(|n| n.is_text() || n.has_tag_name("tspan"));
    let text: String = node.descendants().filter(|n| n.is_text()).filter_map(|n| n.text()).collect();
    text.trim_matches([' ', '\n'])
        .strip_prefix("Template v.")
        .filter(|v| node.has_tag_name("text") && placed && plain && ["1.0", "2.0", "3.0", "4.0", "5.0", "6.0", "7.0"].contains(v))
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| "an SF Symbols template whose version isn't written as the SF Symbols app writes 1.0 to 7.0 is not supported by this actool".into())
}

/// The left and the right margin of the glyph `id`: its own guides', or else
/// those of Regular-M's, Regular-S's or of no glyph, the first there is both of.
/// A template of version 2 or later has a margin from its guide to the box of
/// the glyph the guide is named after (Regular-M's for one of no glyph), and the
/// glyphs without guides of their own take it as it is; one of version 1 or of
/// none has the guides' widths (59 catalogs of ours, 41 with guides of a width of
/// its own each, and 46 with a version). `boxes`: each glyph's start and end.
fn margins<'a>(guides: roxmltree::Node<'a, 'a>, id: &str, version: f64, boxes: &[(&str, [f64; 2])], sheet: &Sheet<'a>) -> Result<Option<[f64; 2]>, String> {
    let unknown = || String::from("an SF Symbols template with margin guides of this kind is not supported by this actool");
    for glyph in [id, "Regular-M", "Regular-S", ""] {
        let named = |side: &str| {
            let id = if glyph.is_empty() { format!("{side}-margin") } else { format!("{side}-margin-{glyph}") };
            guides.document().descendants().filter(|n| n.attribute("id") == Some(&id)).collect::<Vec<_>>()
        };
        let (left, right) = match (&named("left")[..], &named("right")[..]) {
            ([], []) => continue,
            ([left], [right]) => (margin(guides, *left, sheet).ok_or_else(unknown)?, margin(guides, *right, sheet).ok_or_else(unknown)?),
            _ => return Err(unknown()),
        };
        if version >= 2.0 {
            let of = if glyph.is_empty() { "Regular-M" } else { glyph };
            let Some((_, [start, end])) = boxes.iter().find(|b| b.0 == of) else {
                return Err(format!("an SF Symbols template with margin guides for a {of} glyph it doesn't have, which Xcode refuses, is not supported by this actool"));
            };
            return Ok(Some([start - left.0, right.0 - end]));
        }
        // (A path without a width is as if it weren't there; whether one of the
        // two so is, isn't known.)
        match (left.1 > 0.0, right.1 > 0.0) {
            (true, true) => return Ok(Some([left.1, right.1])),
            (false, false) => continue,
            _ => return Err(unknown()),
        }
    }
    if version >= 3.0 {
        return Err("an SF Symbols template without margin guides for Regular-M or Regular-S, which Xcode requires, is not supported by this actool".into());
    }
    Ok(None)
}

/// How far `node` is moved with all it's in; None where one of them is turned or
/// scaled.
fn moved(node: roxmltree::Node) -> Option<(f64, f64)> {
    node.ancestors().filter_map(|n| n.attribute("transform")).try_fold((0.0, 0.0), |sum, transform| {
        let of = translation(transform)?;
        Some((sum.0 + of.0, sum.1 + of.1))
    })
}

/// The translation a `transform` is, as `matrix(1 0 0 1 x y)` or
/// `translate(x y)`.
fn translation(transform: &str) -> Option<(f64, f64)> {
    let moved = transform.strip_prefix("matrix(1 0 0 1 ").or_else(|| transform.strip_prefix("translate("))?;
    let (x, y) = moved.strip_suffix(')')?.trim().split_once([' ', ','])?;
    Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
}

/// Half the width of a guide's stroke, by which it stands out on every side; 0
/// where it has none one sees, None where that isn't known.
fn outset<'a>(node: roxmltree::Node<'a, 'a>, sheet: &Sheet<'a>) -> Option<f64> {
    // Its own or the nearest above it: a `style`'s, or else an attribute's, or else
    // a class's.
    let own = |n: roxmltree::Node<'a, 'a>, name: &str| {
        let style = n.attribute("style").and_then(|s| s.split(';').filter_map(|p| p.split_once(':')).filter(|(k, _)| k.trim() == name).last()).map(|(_, v)| v.trim());
        let class = || n.attribute("class")?.split(' ').filter_map(|c| sheet.rules.get(c).filter(|_| !sheet.late)?.iter().rfind(|(k, _)| **k == name)).last().map(|(_, v)| *v);
        style.or_else(|| n.attribute(name)).or_else(class)
    };
    let value = |name: &str| node.ancestors().find_map(|n| own(n, name));
    let hidden = |v: Option<&str>| v.map_or(Some(false), |v| v.parse::<f64>().ok().map(|v| v == 0.0));
    // (One above it hides it, too; of which kinds, isn't known.)
    if value("stroke").is_some_and(|v| v != "none") && node.ancestors().skip(1).any(|n| own(n, "opacity").is_some() || own(n, "stroke-opacity").is_some()) {
        return None;
    }
    if value("stroke").is_none_or(|v| v == "none") || hidden(own(node, "opacity"))? || hidden(own(node, "stroke-opacity"))? {
        return Some(0.0);
    }
    value("stroke-width").map_or(Some(0.5), |w| w.trim_end_matches("px").parse::<f64>().ok().map(|w| w / 2.0))
}

/// Where the margin guide `node` starts, and how wide it is; None where that
/// isn't known. (With the stroke of a path or a rectangle, but not a line's.)
fn margin<'a>(guides: roxmltree::Node<'a, 'a>, node: roxmltree::Node<'a, 'a>, sheet: &Sheet<'a>) -> Option<(f64, f64)> {
    let by = moved(node).filter(|_| node.ancestors().any(|a| a == guides))?.0;
    let number = |name: &str| node.attribute(name)?.parse::<f64>().ok();
    let more = if node.has_tag_name("line") { 0.0 } else { outset(node, sheet)? };
    match node.tag_name().name() {
        "line" => Some((number("x1")?.min(number("x2")?) + by, 0.5)),
        "rect" => Some((number("x")? + by - more, number("width")? + 2.0 * more)),
        "path" => {
            let (mut low, mut high, mut at, mut start) = (f64::MAX, f64::MIN, 0.0, 0.0);
            for command in svgtypes::PathParser::from(node.attribute("d")?) {
                use svgtypes::PathSegment::*;
                let command = command.ok()?;
                match command {
                    MoveTo { abs, x, .. } | LineTo { abs, x, .. } | HorizontalLineTo { abs, x } => at = if abs { x } else { at + x },
                    VerticalLineTo { .. } => {}
                    ClosePath { .. } => at = start,
                    _ => return None,
                }
                if matches!(command, MoveTo { .. }) {
                    start = at;
                }
                (low, high) = (low.min(at), high.max(at));
            }
            (low <= high).then_some((low + by - more, high - low + 2.0 * more))
        }
        _ => None,
    }
}

/// How far down the guide `id` is: a level line, alone of its name, neither
/// turned nor scaled; and how far its stroke stands out. (Another's place is the
/// middle of its box.)
fn guide<'a>(guides: roxmltree::Node<'a, 'a>, id: &str, sheet: &Sheet<'a>) -> Option<(f64, f64)> {
    let mut named = guides.document().descendants().filter(|n| n.attribute("id") == Some(id));
    let node = named.next().filter(|n| n.ancestors().any(|a| a == guides))?;
    let by = moved(node)?.1;
    let number = |name: &str| node.attribute(name)?.parse::<f64>().ok();
    let y = match node.tag_name().name() {
        "line" => number("y1").filter(|y| number("y2") == Some(*y)),
        "path" => {
            let mut level = None;
            for command in svgtypes::PathParser::from(node.attribute("d")?) {
                use svgtypes::PathSegment::*;
                let y = match command.ok()? {
                    MoveTo { abs: true, y, .. } if level.is_none() => y,
                    LineTo { abs: true, y, .. } => y,
                    LineTo { abs: false, y, .. } if y == 0.0 => continue,
                    HorizontalLineTo { .. } => continue,
                    _ => return None,
                };
                if *level.get_or_insert(y) != y {
                    return None;
                }
            }
            level
        }
        _ => None,
    };
    Some((y.filter(|_| named.next().is_none())? + by, outset(node, sheet)?))
}

/// A glyph's group of paths at `scale`: its paths rewritten (each
/// command's letter, then its numbers as %g writes them, a space between
/// numbers but before a minus), its view box their bounds (SVG's, arcs'
/// radii scaled up to reach), the group moved to its corner (probes of
/// paths, margins, offsets and commands).
fn glyph(group: roxmltree::Node, weight: u16, size: u16, baseline: f64, cap_height: f64, scale: f64, sheet: &Sheet, rules: &str, times: Option<usize>) -> Result<Glyph, String> {
    if let Some(a) = group.attributes().find(|a| !["id", "transform"].contains(&a.name())) {
        return Err(format!("the glyph group's {} attribute is not supported by this actool", a.name()));
    }
    let origin = moved(group).ok_or("the glyph group's transform attribute is not supported by this actool")?;
    let mut bounds = Bounds { origin, ..Default::default() };
    let mut drawing = Drawing::default();
    contents(group, &mut bounds, &mut drawing, sheet, scale)?;
    let (Some((min_x, max_x)), Some((min_y, max_y))) = (bounds.x, bounds.y) else {
        return Err("an empty glyph is not supported by this actool".into());
    };
    let (width, height) = ((max_x - min_x) * scale, (max_y - min_y) * scale);
    // Scaled, then moved.
    let between = |from: f64, to: f64| to * scale - from * scale;
    let (left, top, depth) = (between(min_x, bounds.origin.0), between(min_y, bounds.origin.1), between(baseline, max_y));
    let write = |number: fn(f64) -> String, rules: &str, paths: &str| {
        let [w, h, s, x, y] = [width, height, scale, left, top].map(number);
        format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg version=\"1.1\" viewBox=\"0 0 {w} {h}\">{rules}<g id=\"s\" transform=\"matrix({s} 0 0 {s} {x} {y})\">{paths}</g></svg>\n")
    };
    let svg = write(g, rules, &drawing.written);
    let whole = |paths: &str| Layer { svg: write(|v| v.to_string(), "", paths), clears: None };
    let drawn = vec![whole(&drawing.own.repeat(times.unwrap_or(1)))];
    // (A path that starts with a relative move starts from the origin.)
    let as_one = |layer: Option<&str>| {
        let paths = drawing.paths.iter().filter(|p| layer.is_none_or(|layer| p.1.iter().any(|l| l == layer))).map(|(d, _)| if d.trim_start().starts_with('m') { format!("M0 0{d}") } else { d.clone() });
        whole(&format!("<path d=\"{}\"/>", paths.collect::<Vec<_>>().join(" ")))
    };
    // (From version 4 on each monochrome layer is one, where there are any, and
    // what's in none isn't drawn.)
    let layers: std::collections::BTreeSet<&str> = drawing.paths.iter().filter(|_| times.is_some()).flat_map(|p| &p.1).map(|l| &l[..]).collect();
    let mut drawn_as_one = if layers.is_empty() { vec![as_one(None)] } else { Vec::new() };
    for class in layers {
        let one = as_one(Some(class));
        match (sheet.opacity(class)?, sheet.clears(class)?) {
            (1.0, _) => drawn_as_one.push(one),
            (own, true) => drawn_as_one.push(Layer { clears: Some(own), ..one }),
            (0.0, false) => {}
            (own, false) => drawn_as_one.push(Layer { svg: one.svg.replace("<path ", &format!("<path opacity=\"{own}\" ")), ..one }),
        }
    }
    let tied = [width, height, left, top].into_iter().any(tied);
    let rectangles = drawing.paths.iter().any(|(d, _)| rectangles(d));
    Ok(Glyph { weight, size, svg, drawn, drawn_as_one, turned: bounds.turned, tied, rectangles, curved_stroke: drawing.curved_stroke, width, height, depth, cap_height, margins: None, across: [min_x, max_x], version: 0.0, layers: 0, master: false, enlarged: 1.0, derived: false })
}

/// What a glyph's group holds, as Xcode writes it, and with the template's own
/// numbers; and its paths' data.
#[derive(Default)]
struct Drawing {
    written: String,
    own: String,
    /// Each with the classes of the monochrome layers it's in.
    paths: Vec<(String, Vec<String>)>,
    curved_stroke: bool,
}

/// A style sheet's rules by class: those of one class merged, the last of a
/// property's values kept.
struct Sheet<'a> {
    rules: std::collections::BTreeMap<&'a str, Rule<'a>>,
    /// Whether it comes after the glyphs: they're drawn, then, as if there were none.
    late: bool,
}

/// A rule's properties, by name.
type Rule<'a> = std::collections::BTreeMap<&'a str, &'a str>;

/// The start of the names of the classes the SF Symbols app previews a template
/// with, which Xcode leaves out.
const PREVIEW: &str = "SFSymbolsPreview";
/// And those of the layers it draws in one colour.
const MONOCHROME: &str = "monochrome-";

impl<'a> Sheet<'a> {
    /// The rules of `text`: of classes alone. (One for an element or an `id` is
    /// applied, too. What's beside a comment isn't read as one would think.)
    fn new(text: &'a str, late: bool) -> Result<Self, String> {
        let name = |c: char| c.is_ascii_alphanumeric() || "-_:".contains(c);
        let mut sheet = Self { rules: Default::default(), late };
        let rules = text.trim_end().strip_suffix('}').map(|t| t.split('}').collect::<Vec<_>>());
        if rules.is_none() && !text.trim().is_empty() {
            return Err(Self::UNKNOWN.into());
        }
        for rule in rules.into_iter().flatten() {
            let (selectors, body) = rule.split_once('{').filter(|r| !r.1.contains(['{', '/', '@', '!'])).ok_or(Self::UNKNOWN)?;
            for selector in selectors.split(',') {
                let class = selector.trim().strip_prefix('.').filter(|s| !s.is_empty() && s.chars().all(name)).ok_or(Self::UNKNOWN)?;
                let merged = sheet.rules.entry(class).or_default();
                for declaration in body.split(';').filter(|d| !d.trim().is_empty()) {
                    let (name, value) = declaration.split_once(':').ok_or(Self::UNKNOWN)?;
                    merged.insert(name.trim(), value.trim());
                }
            }
        }
        // (Xcode merges the rules of classes that differ in case alone.)
        let names: std::collections::BTreeSet<String> = sheet.rules.keys().map(|c| c.to_ascii_lowercase()).collect();
        if names.len() < sheet.rules.len() || names.contains("defaults") && !sheet.rules.contains_key("defaults") {
            return Err(Self::UNKNOWN.into());
        }
        Ok(sheet)
    }

    /// The opacity a layer's class gives it. (A sheet after the glyphs counts here.)
    fn opacity(&self, class: &str) -> Result<f64, String> {
        match self.rules.get(class).and_then(|rule| rule.get("opacity")) {
            Some(value) if !plain("opacity", value) => Err(format!("a layer of an SF Symbols template with an opacity of {value} is not supported by this actool")),
            value => Ok(value.map_or(1.0, |v| v.parse().expect("checked"))),
        }
    }

    /// Whether a layer's class clears what's behind it, which shows where it isn't
    /// opaque itself.
    /// (Of other values some do as `true`, `1` and `YES`, and some don't.)
    fn clears(&self, class: &str) -> Result<bool, String> {
        match self.rules.get(class).and_then(|rule| rule.get("-sfsymbols-clear-behind")).copied() {
            None | Some("false") => Ok(false),
            Some("true") => Ok(true),
            Some(value) => Err(format!("a layer of an SF Symbols template with a -sfsymbols-clear-behind of {value} is not supported by this actool")),
        }
    }

    const UNKNOWN: &'static str = "an SF Symbols template with a style sheet of this kind is not supported by this actool";

    /// The rules as Xcode stores them with each of the template's glyphs: those of
    /// the classes `used`, but the previews', and `.defaults`' always; sorted by
    /// name whatever its case, and in each the properties SVG has before the
    /// others.
    fn written(&self, used: &std::collections::BTreeSet<&str>) -> Result<String, String> {
        let mut rules: Vec<_> = self.rules.iter().filter(|(class, _)| (used.contains(*class) || **class == "defaults") && !class.starts_with(PREVIEW)).collect();
        rules.sort_by_key(|(class, _)| class.to_ascii_lowercase());
        let mut out = String::new();
        for (class, rule) in rules {
            out += &format!(".{class}{{");
            for custom in [false, true] {
                for (name, value) in rule.iter().filter(|(name, _)| name.starts_with("-sfsymbols-") == custom) {
                    // (Xcode works out where these are, and stores that.)
                    if *name == "-sfsymbols-clipstroke-attachments" {
                        return Err("an SF Symbols template with attachments of clipped strokes is not supported by this actool".into());
                    }
                    let placed = custom || WRITTEN.contains(name) || ALONE.contains(name) && rule.len() == 1;
                    if !placed || !name.chars().all(|c| c.is_ascii_lowercase() || c == '-') || value.is_empty() || !value.chars().all(|c| c.is_ascii_graphic() && !"&<>\"\\".contains(c) || c == ' ') {
                        return Err(format!("the property {name}: {value} of a class of an SF Symbols template is not supported by this actool"));
                    }
                    out += &format!("{name}:{value};");
                }
            }
            out.push('}');
        }
        Ok(if out.is_empty() { out } else { format!("<defs><style>{out}</style></defs>") })
    }
}

/// The properties whose place in a stored rule is known.
const WRITTEN: [&str; 6] = ["clip-rule", "fill", "opacity", "stroke-linejoin", "stroke", "stroke-width"];

/// Those seen in rules of their own alone.
const ALONE: [&str; 3] = ["enable-background", "font-family", "font-size"];

/// The attributes that say how a path is drawn, which a class's rule may give it.
const DRAWN: [&str; 4] = ["fill", "opacity", "stroke", "stroke-width"];

/// How a path is drawn: what the classes it names give it, the last one named
/// first, but its own attributes before those.
struct Look<'a>(std::collections::BTreeMap<&'static str, &'a str>);

fn look<'a>(n: roxmltree::Node<'a, 'a>, sheet: &Sheet<'a>) -> Result<Look<'a>, String> {
    let mut look = Look(Default::default());
    for class in n.attribute("class").unwrap_or("").split(' ') {
        for (name, value) in sheet.rules.get(class).filter(|_| !sheet.late).into_iter().flatten() {
            if let Some(drawn) = DRAWN.iter().find(|d| *d == name) {
                if !plain(name, value) {
                    return Err(format!("a glyph's <path> whose class gives it a {name} of {value} is not supported by this actool"));
                }
                look.0.insert(drawn, value);
            } else if !name.starts_with("-sfsymbols-") {
                return Err(format!("a glyph's <path> whose class gives it a {name} is not supported by this actool"));
            }
        }
    }
    for name in DRAWN {
        if let Some(value) = n.attribute(name).filter(|v| plain(name, v)) {
            look.0.insert(name, value);
        }
    }
    Ok(look)
}

impl Look<'_> {
    fn number(&self, name: &str) -> f64 {
        self.0.get(name).map_or(1.0, |v| v.parse().expect("checked"))
    }

    fn opacity(&self) -> f64 {
        self.number("opacity")
    }

    /// How wide its stroke is, 0 where it has none, or none one can see.
    fn stroke(&self) -> f64 {
        if self.0.get("stroke").is_some_and(|s| *s != "none") && self.opacity() > 0.0 { self.number("stroke-width") } else { 0.0 }
    }
}

/// How wide the stroke is that something above the glyphs gives them, if any.
fn stroke_above(n: roxmltree::Node) -> Result<Option<f64>, String> {
    let unknown = || Err(String::from("an SF Symbols template with a stroke of this kind above its glyphs is not supported by this actool"));
    let above = |name: &str| n.ancestors().skip(1).find_map(|a| a.attribute(name));
    if n.ancestors().skip(1).filter_map(|a| a.attribute("style")).any(|s| s.contains("stroke")) {
        return unknown();
    }
    match above("stroke") {
        None | Some("none") => Ok(None),
        Some(_) => match above("stroke-width").unwrap_or("1") {
            width if plain("stroke-width", width) => Ok(Some(width.parse().expect("checked"))),
            _ => unknown(),
        },
    }
}

/// Whether a path's attribute of `DRAWN` is one this actool knows how Xcode
/// draws: black, and numbers of digits alone.
fn plain(name: &str, value: &str) -> bool {
    let number = || !value.is_empty() && value.len() < 16 && value.bytes().all(|b| b.is_ascii_digit() || b == b'.') && value.parse::<f64>().is_ok();
    match name {
        "fill" | "stroke" => ["none", "black", "#000", "#000000"].contains(&value),
        "opacity" => number() && value.parse::<f64>().is_ok_and(|v| v <= 1.0),
        "stroke-width" => number(),
        _ => false,
    }
}

/// Adds what's in `group`: paths and groups of them, each with its attributes as
/// they are, by name (55 symbols of ours).
fn contents(group: roxmltree::Node, bounds: &mut Bounds, drawing: &mut Drawing, sheet: &Sheet, scale: f64) -> Result<(), String> {
    for n in group.children().filter(|n| n.is_element()) {
        let (name, path) = (n.tag_name().name(), n.has_tag_name("path"));
        // Each attribute's value as Xcode writes it, and as it's drawn: a stroke
        // as wide as Xcode writes it, so scaled twice.
        let mut attributes: std::collections::BTreeMap<&str, (String, String)> = Default::default();
        let mut own = Bounds { origin: bounds.origin, ..Default::default() };
        let look = look(n, sheet)?;
        for (name, value) in &look.0 {
            let written = if *name == "stroke-width" { g(value.parse::<f64>().expect("checked") * scale) } else { value.to_string() };
            attributes.insert(name, (written.clone(), written));
        }
        for a in n.attributes() {
            // (Another colour is kept, too, but not known to be drawn as the
            // same here.)
            let known = match a.name() {
                "d" => path,
                "id" => true,
                "class" => path,
                "fill-rule" | "clip-rule" => path && ["evenodd", "nonzero"].contains(&a.value()),
                "data-clipstroke-keyframes" => path && a.value().bytes().all(|b| b.is_ascii_digit() || b" .-e".contains(&b)),
                name => path && plain(name, a.value()),
            };
            if !known || a.namespace().is_some() || a.value().contains(['&', '<', '>', '"', '\'', '\n', '\t']) || !a.value().is_ascii() {
                return Err(format!("the {} attribute of a glyph's <{name}> is not supported by this actool", a.name()));
            }
            let written = match a.name() {
                "d" => rewrite(a.value(), &mut own)?,
                "class" => a.value().split(' ').filter(|c| !c.starts_with(PREVIEW)).collect::<Vec<_>>().join(" "),
                name if DRAWN.contains(&name) => continue,
                _ => a.value().into(),
            };
            attributes.insert(a.name(), (written, a.value().into()));
        }
        // (Of 229 random catalogs one had a pixel one level off for such a one.)
        drawing.curved_stroke |= look.stroke() > 0.0 && n.attribute("d").is_some_and(|d| d.contains(|c: char| "cCsSqQtTaA".contains(c)));
        // (Drawn together, the three are some levels off.)
        if look.stroke() > 0.0 && look.0.get("fill") != Some(&"none") && look.opacity() != 1.0 {
            return Err("a glyph's <path> with a fill, a stroke and an opacity is not supported by this actool".into());
        }
        // (A path's box has half its stroke's width more on each side, one above
        // the glyphs too, which isn't drawn.)
        let above = if path { stroke_above(n)? } else { None };
        if above.is_some() && (look.opacity() == 0.0 || look.0.keys().any(|k| k.starts_with("stroke"))) {
            return Err("a glyph's <path> with a stroke or an opacity of 0 of its own and a stroke above it is not supported by this actool".into());
        }
        // (An opacity of 0 above it, or of the path's, hides either: how much of an
        // opacity does, and whose, isn't known.)
        let faded = |a: roxmltree::Node| a.has_attribute("opacity") || a.attribute("style").is_some_and(|s| s.contains("opacity"));
        if (above.is_some() || look.stroke() > 0.0) && n.ancestors().skip(1).any(faded) {
            return Err("an SF Symbols template with an opacity above its glyphs' strokes is not supported by this actool".into());
        }
        bounds.join(own, above.unwrap_or(look.stroke()) / 2.0);
        if !(path || n.has_tag_name("g") && n.has_children()) || path && n.has_children() {
            return Err(format!("a glyph's <{name}> other than a path or a group of them is not supported by this actool"));
        }
        // (The attributes SVG has are before the others.)
        let open = |of: fn(&(String, String)) -> &str| [false, true].iter().flat_map(|other| attributes.iter().filter(move |a| a.0.starts_with("data-") == *other)).map(|(name, a)| format!(" {name}=\"{}\"", of(a))).collect::<String>();
        let end = if path { "/" } else { "" };
        drawing.written += &format!("<{name}{}{end}>", open(|a| &a.0));
        drawing.own += &format!("<{name}{}{end}>", open(|a| &a.1));
        if path {
            let layers = n.attribute("class").unwrap_or("").split(' ').filter(|c| c.starts_with(MONOCHROME)).map(String::from).collect();
            drawing.paths.push((n.attribute("d").unwrap_or("").into(), layers));
        } else {
            contents(n, bounds, drawing, sheet, scale)?;
            drawing.written += "</g>";
            drawing.own += "</g>";
        }
    }
    Ok(())
}

/// Whether `v` is halfway between two numbers of six digits but for its last
/// bits, which then decide what is written. Of 500 random glyphs 44 had such a
/// number and one of them wasn't as Xcode writes it (13.97655, 13.9766 there
/// and 13.9765 here); what sets it apart isn't known.
fn tied(v: f64) -> bool {
    if v == 0.0 {
        return false;
    }
    let digits = v.abs() * 10f64.powi(5 - v.abs().log10().floor() as i32);
    (digits.fract() - 0.5).abs() < 1e-7
}

/// Whether a path is of upright rectangles alone, or all but upright ones, as
/// CoreGraphics takes sides that lean by less than 1 in 4096 for upright. Of
/// 1,465 accepted compiles of symbols with one, 13 had pixels a level off
/// Xcode's, each with a point partway along an upright side.
fn rectangles(d: &str) -> bool {
    use svgtypes::SimplePathSegment as S;
    let mut shapes: Vec<Vec<(f64, f64)>> = Vec::new();
    for segment in svgtypes::SimplifyingPathParser::from(d) {
        match segment {
            Ok(S::MoveTo { x, y }) => shapes.push(vec![(x, y)]),
            Ok(S::LineTo { x, y }) => match shapes.last_mut() {
                Some(shape) => shape.push((x, y)),
                None => return false,
            },
            Ok(S::ClosePath) => {}
            _ => return false,
        }
    }
    // A move after the last close draws nothing.
    shapes.retain(|s| s.len() > 1);
    let level = |a: (f64, f64), b: (f64, f64)| (b.1 - a.1).abs() * 1000.0 <= (b.0 - a.0).abs();
    let upright = |a: (f64, f64), b: (f64, f64)| (b.0 - a.0).abs() * 1000.0 <= (b.1 - a.1).abs();
    let near = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6;
    !shapes.is_empty()
        && shapes.iter().all(|shape| {
            let mut points = shape.clone();
            points.dedup_by(|a, b| near(*a, *b));
            while points.len() > 1 && near(points[0], points[points.len() - 1]) {
                points.pop();
            }
            // Its corners: the points where a level side meets an upright one.
            let n = points.len();
            let turns = |i: usize| {
                let (a, b, c) = (points[(i + n - 1) % n], points[i], points[(i + 1) % n]);
                !(level(a, b) && level(b, c) || upright(a, b) && upright(b, c))
            };
            let sides = (0..n).all(|i| level(points[i], points[(i + 1) % n]) || upright(points[i], points[(i + 1) % n]));
            n >= 4 && sides && (0..n).filter(|&i| turns(i)).count() == 4
        })
}

/// A number as C's `%g` writes it (six significant digits, no trailing
/// zeros), a negative zero `-0`.
fn g(v: f64) -> String {
    if v == 0.0 {
        return if v.is_sign_negative() { "-0" } else { "0" }.into();
    }
    let e = format!("{v:.5e}");
    let (mantissa, exp) = e.split_once('e').expect("an exponent");
    let exp: i32 = exp.parse().expect("an integer exponent");
    let trim = |s: String| if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
    if !(-4..6).contains(&exp) {
        format!("{}e{}{:02}", trim(mantissa.to_string()), if exp < 0 { '-' } else { '+' }, exp.abs())
    } else {
        trim(format!("{v:.*}", (5 - exp).max(0) as usize))
    }
}

/// The bounds of a glyph's points on the template's canvas, where its group
/// is moved to `origin`: that far from 0, sums round otherwise, which
/// decides the last digit of a number that is a tie to six (4 of 48 probes).
#[derive(Default)]
struct Bounds {
    origin: (f64, f64),
    /// Whether an arc among them is rotated: then their last digits aren't
    /// established (crate::svgfills::arc).
    turned: bool,
    x: Option<(f64, f64)>,
    y: Option<(f64, f64)>,
}

impl Bounds {
    fn add(&mut self, x: f64, y: f64) {
        let grow = |b: &mut Option<(f64, f64)>, v: f64| *b = Some(b.map_or((v, v), |(lo, hi)| (lo.min(v), hi.max(v))));
        grow(&mut self.x, x + self.origin.0);
        grow(&mut self.y, y + self.origin.1);
    }

    /// Adds `other`'s box, `more` larger on each side.
    fn join(&mut self, other: Self, more: f64) {
        let union = |b: &mut Option<(f64, f64)>, o: Option<(f64, f64)>| {
            if let Some((lo, hi)) = o.map(|(lo, hi)| (lo - more, hi + more)) {
                *b = Some(b.map_or((lo, hi), |(l, h)| (l.min(lo), h.max(hi))));
            }
        };
        union(&mut self.x, other.x);
        union(&mut self.y, other.y);
        self.turned |= other.turned;
    }
}

/// A path's data rewritten, its points added to `bounds`: a curve's control
/// points with its ends, and an arc's as the cubics it is drawn with (probes
/// of each command with control points beyond the curve, and of arcs
/// starting off an axis, 90 to 200 degrees, circular and elliptical).
fn rewrite(d: &str, bounds: &mut Bounds) -> Result<String, String> {
    use svgtypes::PathSegment as S;
    let mut out = String::new();
    let (mut cx, mut cy, mut sx, mut sy) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    // The last control point, for smooth curves: (cubic, quadratic).
    let mut last_cubic: Option<(f64, f64)> = None;
    let mut last_quad: Option<(f64, f64)> = None;
    for seg in svgtypes::PathParser::from(d) {
        let seg = seg.map_err(|e| format!("its path data: {e}"))?;
        let (letter, abs, numbers): (char, bool, Vec<f64>) = match seg {
            S::MoveTo { abs, x, y } => ('m', abs, vec![x, y]),
            S::LineTo { abs, x, y } => ('l', abs, vec![x, y]),
            S::HorizontalLineTo { abs, x } => ('h', abs, vec![x]),
            S::VerticalLineTo { abs, y } => ('v', abs, vec![y]),
            S::CurveTo { abs, x1, y1, x2, y2, x, y } => ('c', abs, vec![x1, y1, x2, y2, x, y]),
            S::SmoothCurveTo { abs, x2, y2, x, y } => ('s', abs, vec![x2, y2, x, y]),
            S::Quadratic { abs, x1, y1, x, y } => ('q', abs, vec![x1, y1, x, y]),
            S::SmoothQuadratic { abs, x, y } => ('t', abs, vec![x, y]),
            S::EllipticalArc { abs, rx, ry, x_axis_rotation, large_arc, sweep, x, y } => ('a', abs, vec![rx, ry, x_axis_rotation, large_arc as u8 as f64, sweep as u8 as f64, x, y]),
            S::ClosePath { abs } => ('z', abs, Vec::new()),
        };
        out.push(if abs { letter.to_ascii_uppercase() } else { letter });
        for (k, v) in numbers.iter().enumerate() {
            // None before a minus, but one before a negative zero's.
            if k > 0 && *v >= 0.0 {
                out.push(' ');
            }
            out += &g(*v);
        }
        // Absolute points.
        let (ox, oy) = if abs { (0.0, 0.0) } else { (cx, cy) };
        let p = |i: usize| (numbers[i] + ox, numbers[i + 1] + oy);
        match letter {
            'm' => {
                (cx, cy) = p(0);
                (sx, sy) = (cx, cy);
                bounds.add(cx, cy);
                last_cubic = None;
                last_quad = None;
            }
            'l' => {
                (cx, cy) = p(0);
                bounds.add(cx, cy);
                last_cubic = None;
                last_quad = None;
            }
            'h' => {
                cx = numbers[0] + if abs { 0.0 } else { cx };
                bounds.add(cx, cy);
                last_cubic = None;
                last_quad = None;
            }
            'v' => {
                cy = numbers[0] + if abs { 0.0 } else { cy };
                bounds.add(cx, cy);
                last_cubic = None;
                last_quad = None;
            }
            'c' | 's' => {
                let (c1, c2, end) = if letter == 'c' {
                    (p(0), p(2), p(4))
                } else {
                    (last_cubic.map_or((cx, cy), |(lx, ly)| (2.0 * cx - lx, 2.0 * cy - ly)), p(0), p(2))
                };
                for (x, y) in [(cx, cy), c1, c2, end] {
                    bounds.add(x, y);
                }
                last_cubic = Some(c2);
                last_quad = None;
                (cx, cy) = end;
            }
            'q' | 't' => {
                let (c, end) = if letter == 'q' { (p(0), p(2)) } else { (last_quad.map_or((cx, cy), |(lx, ly)| (2.0 * cx - lx, 2.0 * cy - ly)), p(0)) };
                // Its own control point, not its cubic's.
                for (x, y) in [(cx, cy), c, end] {
                    bounds.add(x, y);
                }
                last_quad = Some(c);
                last_cubic = None;
                (cx, cy) = end;
            }
            'a' => {
                let end = p(5);
                bounds.add(cx, cy);
                bounds.add(end.0, end.1);
                let cubics = crate::svgfills::arc((cx, cy), (numbers[0], numbers[1]), numbers[2], numbers[3] != 0.0, numbers[4] != 0.0, end);
                for (x, y) in cubics.into_iter().flatten().flatten() {
                    bounds.add(x, y);
                }
                bounds.turned |= numbers[2] != 0.0;
                (cx, cy) = end;
                last_cubic = None;
                last_quad = None;
            }
            _ => {
                (cx, cy) = (sx, sy);
                last_cubic = None;
                last_quad = None;
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{glyphs, rectangles, tied};

    /// A template of the version `text`, with `margins` and a triangle for each of `ids`.
    fn template(text: &str, margins: &str, ids: &[&str]) -> String {
        let guides: String = [("S", 696.0, 625.541), ("M", 1126.0, 1055.54), ("L", 1556.0, 1485.54)]
            .iter()
            .map(|(size, base, cap)| format!(r#"<line id="Baseline-{size}" x1="263" x2="3036" y1="{base}" y2="{base}"/><line id="Capline-{size}" x1="263" x2="3036" y1="{cap}" y2="{cap}"/>"#))
            .collect();
        let shapes: String = ids.iter().map(|id| format!(r#"<g id="{id}" transform="matrix(1 0 0 1 1391 1126)"><path d="M12 -48L52 -30L20 -8Z"/></g>"#)).collect();
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg"><g id="Notes">{text}</g><g id="Guides">{guides}{margins}</g><g id="Symbols">{shapes}</g></svg>"#)
    }

    /// The metrics Xcode stores, in units (46 catalogs of ours), and what
    /// it refuses or isn't known.
    #[test]
    fn a_deep_template_is_an_error() {
        let deep = format!("<svg xmlns='http://www.w3.org/2000/svg'>{}{}</svg>", "<g>".repeat(100_000), "</g>".repeat(100_000));
        assert!(glyphs(&deep, 100.0).err().unwrap().contains("nested more than 100 deep"));
    }

    #[test]
    fn versions_and_margins() {
        let says = |v: &str| format!(r#"<text id="template-version">Template v.{v}</text>"#);
        let pair = |id: &str| format!(r#"<line id="left-margin{id}" x1="1385" x2="1385" y1="1030" y2="1150"/><line id="right-margin{id}" x1="1461" x2="1461" y1="1030" y2="1150"/>"#);
        let (m, one) = (pair("-Regular-M"), ["Regular-M"]);
        let stored = |text: &str, margins: &str| glyphs(&template(text, margins, &one), 17.0).map(|(g, _)| (g[0].version, g[0].margins));
        assert_eq!(stored(&says("2.0"), &m), Ok((2.0, Some([18.0, 18.0]))));
        assert_eq!(stored(&says("5.0"), &pair("")), Ok((5.0, Some([18.0, 18.0]))));
        assert_eq!(stored(&says("1.0"), &m), Ok((1.0, Some([0.5, 0.5]))));
        assert_eq!(stored("<text>Template v.3.0</text>", &m), Ok((0.0, Some([0.5, 0.5]))));
        assert_eq!(stored(&says("2.0"), ""), Ok((2.0, None)));
        for (text, margins) in [(says("3.0"), ""), (says("3.0"), &pair("-Regular-S")[..]), (says("8.0"), &m[..]), (says(""), &m[..]), (says("2.5"), &m[..]), (says("3.0") + &says("3.0"), &m[..]), (says("3.0").replace("Template", "Version"), &m[..]), (says("3.0").replace("text", "circle"), &m[..]), (says("3.0").replace("Te", "<a/>Te"), &m[..])] {
            assert!(stored(&text, margins).is_err(), "{text} {margins}");
        }
        // Where and how else the version is written.
        for text in [
            format!("<g><g id=\"Group\">{}</g></g>", says("4.0")),
            says("4.0").replace("Template v.4.0", "\n  <tspan x=\"2\"><tspan>Template v.</tspan></tspan><tspan>4.0</tspan>\n"),
        ] {
            assert_eq!(stored(&text, &m), Ok((4.0, Some([18.0, 18.0]))), "{text}");
        }
        for text in [says("3.0").replace("text", "desc"), String::from(r#"<path id="template-version" d="M1 1L2 1L2 2Z"/>"#), String::from(r#"<text><tspan id="template-version">Template v.4.0</tspan></text>"#)] {
            assert_eq!(stored(&text, &m), Ok((0.0, Some([0.5, 0.5]))), "{text}");
        }
        let masters = ["Regular-M", "Ultralight-S", "Regular-S", "Black-S"];
        let sizes = |ids: &[&str], guides: &str| glyphs(&template(&says("3.0"), guides, ids), 17.0).map(|(g, _)| g.iter().filter(|g| !g.derived).map(|g| g.enlarged).collect::<Vec<_>>());
        assert_eq!(sizes(&masters, &m), Ok(vec![1.0; 4]));
        let own: String = masters[1..].iter().map(|id| pair(&format!("-{id}"))).collect();
        assert_eq!(sizes(&masters, &own), Ok(vec![1.276, 1.0, 1.0, 1.0]));
        assert!(sizes(&masters, &pair("-Regular-S")).is_err());
        for (weight, size, expected) in [(2, 1, [0.7741936, 0.2258065, 0.0]), (8, 2, [0.0500726, 0.3325567, 0.8933707]), (3, 3, [1.0293361, 0.6176639, 0.0]), (6, 3, [0.4069915, 0.8596275, 0.3803810]), (9, 3, [0.0263460, 0.4244873, 1.1961666]), (8, 1, [0.0, 0.2360210, 0.7639790])] {
            assert!(super::shares(weight, size).iter().zip(expected).all(|(a, b)| (a - b).abs() < 2e-7), "{weight} {size}");
        }
        assert!(glyphs(&template("", &m, &masters), 17.0).is_ok());
        assert!(glyphs(&template(&says("3.0"), &m, &masters[..3]), 17.0).is_ok());
    }

    /// Classes Xcode stores as they are, and those it does more with (more
    /// than 300 templates of ours).
    #[test]
    fn classes() {
        let stored = |class: &str| glyphs(&template("", "", &["Regular-M"]).replace("<path d", &format!("<path class=\"{class}\" d")), 17.0).map(|(g, _)| g[0].svg.contains(&format!("<path class=\"{class}\" d=")));
        for class in ["", "st0", "monochrome-0", "monochrome-1 b"] {
            assert_eq!(stored(class), Ok(true), "{class}");
        }
        for (class, left) in [("multicolor-0:tintColor", "multicolor-0:tintColor"), ("monochrome-0 SFSymbolsPreviewWireframe", "monochrome-0")] {
            let (drawn, _) = glyphs(&template("", "", &["Regular-M"]).replace("<path d", &format!("<path class=\"{class}\" d")), 17.0).unwrap();
            assert!(drawn[0].svg.contains(&format!("<path class=\"{left}\" d=")), "{class}");
        }
        // What's stored of a style sheet: the rules of classes something has.
        let rules = |sheet: &str, class: &str| glyphs(&template(&format!("<style>{sheet}</style><rect class=\"{class}\"/>"), "", &["Regular-M"]), 17.0).map(|(g, _)| g[0].svg.split("<style>").nth(1).map(|s| s.split("</style>").next().unwrap_or("").to_string()));
        for (sheet, class, stored) in [
            (".st9, .st0 {fill:none}", "st0", Some(".st0{fill:none;}")),
            (".st0{fill:none}", "st1", None),
            (".b{stroke:#000;fill:none}.A{opacity:0.5}", "b A", Some(".A{opacity:0.5;}.b{fill:none;stroke:#000;}")),
            (".defaults{-sfsymbols-motion-group:1}", "", Some(".defaults{-sfsymbols-motion-group:1;}")),
            (".SFSymbolsPreviewWireframe{fill:none}", "SFSymbolsPreviewWireframe", None),
        ] {
            assert_eq!(rules(sheet, class), Ok(stored.map(String::from)), "{sheet}");
        }
        for (sheet, class) in [(".st0{fill:none}", "ST0"), (".st0{color:red;fill:none}", "st0"), (".st0{-sfsymbols-clipstroke-attachments:1 4 0 1 0 0}", "st0")] {
            assert!(rules(sheet, class).is_err(), "{sheet}");
        }
        let sheet = |rules: &str| glyphs(&template(&format!("<style>{rules}</style>"), "", &["Regular-M"]), 17.0).is_ok();
        for rules in ["", " ", ".st0{fill:none;stroke:#000000}", "\n.a, .multicolor-0:white {opacity:0.5}\n.b{}\n"] {
            assert!(sheet(rules), "{rules}");
        }
        for rules in ["path{fill:#00FF00}", "#Regular-M{fill:#00FF00}", "*{opacity:0.5}", ".a .b{opacity:0.5}", "path.a{}", "/* .a */.a{opacity:0.5}", "@media print{.a{opacity:0.5}}", ".a{opacity:0.5"] {
            assert!(!sheet(rules), "{rules}");
        }
        // How many times a glyph is drawn: from version 4 on, once for each class of
        // a monochrome layer.
        for (version, times) in [("1.0", 1), ("3.0", 1), ("4.0", 2), ("7.0", 2)] {
            let version = format!(r#"<text id="template-version">Template v.{version}</text>"#);
            let margins = r#"<line id="left-margin" x1="1385" x2="1385"/><line id="right-margin" x1="1461" x2="1461"/>"#;
            let of = |class: &str| glyphs(&template(&version, margins, &["Regular-M"]).replace("<path d", &format!("<path class=\"{class}\" d")), 17.0).unwrap().0[0].drawn[0].svg.matches("<path").count();
            assert_eq!([of("st0"), of("monochrome-0"), of("b monochrome-0 monochrome-1")], [1, 1, times], "{version}");
        }
        let above = |attributes: &str, tag: &str| glyphs(&template("", "", &["Regular-M"]).replacen(tag, &format!("{tag} {attributes}"), 1), 17.0).is_ok();
        for (attributes, group, root) in [
            (r#"fill="none" fill-rule="nonzero""#, true, true),
            (r#"opacity="0.5" display="none" clip-path="url(#a)" style="fill:none; enable-background:new 0 0 9 9;""#, true, true),
            (r#"stroke="none" stroke-width="1""#, true, true),
            (r#"width="3300" height="2200" viewBox="0 0 3300 2200" x="0px" y="0px" version="1.1" xml:space="preserve""#, false, true),
            (r#"xmlns:i="http://www.inkscape.org/namespaces/inkscape" i:version="1.2""#, false, true),
            (r#"xmlns:i="http://www.inkscape.org/namespaces/inkscape" i:label="a""#, false, false),
            (r#"transform="translate(3 0)""#, true, true),
            (r#"transform="scale(2)""#, false, false),
            (r#"style="transform:translate(3px)""#, false, false),
            (r#"style="fill:none;transform : translate(3px)""#, false, false),
            (r#"stroke="black""#, true, true),
            (r#"style="stroke:black""#, false, false),
            (r#"unknown="1""#, false, false),
        ] {
            assert_eq!((above(attributes, "<g id=\"Symbols\""), above(attributes, "<svg")), (group, root), "{attributes}");
        }
        assert!(glyphs(&template("<g id=\"Regular-M\"/>", "", &["Regular-M"]), 17.0).is_err());
        // A class with a rule above the glyphs or the guides (923 and then 806 templates
        // of ours), and an opacity above a stroke.
        for tag in ["<g id=\"Symbols\"", "<g id=\"Guides\"", "<svg"] {
            for (class, read) in [("b", false), ("c", true)] {
                let text = template("<style>.b{fill:none}</style>", "", &["Regular-M"]).replacen(tag, &format!("{tag} class=\"{class}\""), 1);
                assert_eq!(glyphs(&text, 17.0).is_ok(), read, "{tag} {class}");
            }
        }
        assert!(!above(r#"stroke="black" opacity="0""#, "<g id=\"Symbols\""));
        // A layer's opacity and whether it clears, in a late sheet too.
        for (rule, read) in [("opacity:0.5", true), ("opacity:50%", false), ("opacity:2", false), ("opacity:nan", false), ("-sfsymbols-clear-behind:true;opacity:0.5", true), ("-sfsymbols-clear-behind:false", true), ("-sfsymbols-clear-behind:YES", false), ("-sfsymbols-clear-behind:1", false)] {
            let text = template(r#"<text id="template-version">Template v.4.0</text>"#, r#"<line id="left-margin" x1="1385" x2="1385"/><line id="right-margin" x1="1461" x2="1461"/>"#, &["Regular-M"]).replace("<path d", "<path class=\"monochrome-0\" d");
            assert_eq!(glyphs(&text.replace("</svg>", &format!("<style>.monochrome-0{{{rule}}}</style></svg>")), 17.0).is_ok(), read, "{rule}");
        }
    }

    /// Which strokes of guides make a difference to Xcode (555 catalogs of ours).
    #[test]
    fn strokes_of_guides() {
        let says = r#"<text id="template-version">Template v.3.0</text>"#;
        let margins = |shape: &str, a: &str| ["left", "right"].map(|side| format!(r#"<{shape} id="{side}-margin-Regular-M" {a}/>"#)).concat();
        let (line, path, rect) = (r#"x1="1385" x2="1385""#, r#"d="M1385 1030V1150""#, r#"x="1385" width="9""#);
        let of = |text: &str| glyphs(text, 17.0).unwrap().0[0].margins.unwrap().map(|m| (m * 100.0).round() / 100.0);
        for (shape, at, stroke, more) in [
            ("line", line, r#"stroke="red" stroke-width="3""#, 0.0),
            ("path", path, r##"stroke="#00AEEF" stroke-width="0.5""##, 0.25),
            ("path", path, r#"style="stroke:red""#, 0.5),
            ("path", path, r#"stroke="none" stroke-width="3" fill="red""#, 0.0),
            ("path", path, r#"stroke="red" opacity="0""#, 0.0),
            ("rect", rect, r#"stroke="red" stroke-width="3""#, 1.5),
            ("rect", rect, "", 0.0),
        ] {
            // (Both guides are at the same place here, 18 before the glyph.)
            let [left, right] = of(&template(says, &margins(shape, &format!("{at} {stroke}")), &["Regular-M"]));
            assert_eq!([left, right], [18.0 + more, -58.0 - more], "{shape} {stroke}");
        }
        // A `style` counts before an attribute, and that before a class's rule (192
        // templates of ours); a class of the guides' group is weaker than the guide's own.
        let ruled = |rule: &str, a: &str| of(&template(&format!("{says}<style>.b{{{rule}}}</style>"), &margins("path", &format!("{path} {a}")), &["Regular-M"]))[0] - 18.0;
        for (rule, a, more) in [
            ("stroke:red;stroke-width:3", "", 1.5),
            ("stroke:red;stroke-width:3", r#"stroke-width="7""#, 3.5),
            ("stroke:red;stroke-width:3", r#"stroke="none""#, 0.0),
            ("opacity:0", r#"stroke="red" opacity="1""#, 0.5),
            ("stroke-width:3", r#"style="stroke:red;stroke-width:5""#, 2.5),
        ] {
            assert_eq!(ruled(rule, &format!("class=\"b\" {a}")), more, "{rule} {a}");
        }
        // Level guides are taken at their upper edges.
        let text = template(says, &margins("line", line), &["Regular-M"]);
        let tall = |text: &str| glyphs(text, 17.0).unwrap().0[0].cap_height;
        assert_eq!(tall(&text.replace("id=\"Baseline-", "stroke=\"red\" stroke-width=\"3\" id=\"Baseline-")), tall(&text) - 1.5);
        assert_eq!(tall(&text.replace("line id=", "line stroke=\"red\" id=")), tall(&text));
    }

    /// A glyph drawn from masters with a corner on the canvas' edge at a height
    /// halfway between two 1/4096 of a pixel: Xcode has the pixel there a level of
    /// 224 at 3x and 20 points, `render_glyph` 225 (found in a random template).
    #[test]
    fn a_corner_between_two_heights() {
        let masters = [
            ("Ultralight-S", "M5.01 -53.02L40.84 -50.72L37.84 -11.70L6.51 -13.90Z"),
            ("Regular-S", "M2.38 -55.65L43.48 -53.35L40.48 -9.07L3.88 -11.27Z"),
            ("Black-S", "M-1.57 -59.60L47.43 -57.30L44.43 -5.12L-0.07 -7.32Z"),
        ];
        let shapes: String = masters.iter().map(|(id, d)| format!(r#"<g id="{id}"><path d="{d}"/></g>"#)).collect();
        let guides: String = masters.iter().map(|(id, _)| format!(r#"<line id="left-margin-{id}" x1="-9" x2="-9"/><line id="right-margin-{id}" x1="60" x2="60"/>"#)).collect();
        let text = template(r#"<text id="template-version">Template v.5.0</text>"#, &guides, &[]).replace(r#"<g id="Symbols">"#, &format!(r#"<g id="Symbols">{shapes}"#));
        let (all, _) = glyphs(&text, 17.0).unwrap();
        let medium = all.iter().find(|g| g.derived && g.size == super::SIZE_MEDIUM).unwrap();
        let sure = |points: f64| {
            let k = points * 3.0 / 17.0;
            let pixels = ((medium.width * k).ceil() as u32, (medium.height * k).ceil() as u32);
            crate::vector::render_glyph(medium.drawn[0].svg.as_bytes(), (medium.width, medium.height), k, pixels, false, &mut Default::default()).unwrap().1
        };
        assert_eq!([15.0, 17.0, 20.0].map(sure), [true, true, false]);
    }

    #[test]
    fn paths_of_rectangles() {
        for d in [
            "M3.8 -23h116.32v31h-116.32z",
            "M0 0L10 0L10 10L0 10L0 0Z",
            "M0 0H5H10V10H0Z",
            "M0 0h9v9h-9zM20 0h9v9h-9z",
            "M-4.2610 -66.6448 L106.11 -66.6448 L106.107 42.92 L-4.261 42.92 Z",
        ] {
            assert!(rectangles(d), "{d}");
        }
        for d in ["M0 0L10 1L10 10L0 10Z", "M0 0h9v9z", "M0 0h9v9h-3v-3h-6z", "M0 0h9v9h-9zM0 0C1 1 2 2 3 3Z", "M0 0h9v9h-9zM0 0L5 5L9 0Z", ""] {
            assert!(!rectangles(d), "{d}");
        }
    }

    #[test]
    fn ties() {
        // Sizes of a real symbol and a random one, a last bit or so off them.
        for v in [16.83425, 13.97655, 82.215 * 0.17, 99.025 * 0.17, -9.123455, 0.1234565] {
            assert!(tied(v), "{v}");
        }
        for v in [0.0, 1.7, 16.8342, 13.97654, 13.97656, 0.123456] {
            assert!(!tied(v), "{v}");
        }
    }
}
