//! Icon Composer documents (docs/clean-room/actool.md#icon-composer-documents):
//! the layered renditions Xcode compiles a document to (its images as
//! Vector renditions, a stack and a group per appearance, the colours and
//! gradients they name), byte for byte, and this actool's own flat
//! renderings for the rasters Xcode writes beside them.

use crate::car::{self, Facet, Rendition};
use crate::image::Rgba;
use crate::{dmp2, name_identifier};
use serde_json::{Map, Value};
use std::path::Path;

/// The canvas of an icon, in pixels (and points: Icon Composer's documents
/// are 1024 pt square at 1x).
pub const CANVAS: u32 = 1024;

/// Further off than any canvas or shadow's tile reaches.
const FAR: f64 = 4096.0;

pub const PART_ICON_STACK: u16 = 245;
pub const PART_ICON_GROUP: u16 = 246;
pub const PART_GRADIENT: u16 = 247;
pub(crate) const LAYOUT_VECTOR: u16 = 9;
const LAYOUT_ICON_STACK: u16 = 1019;
const LAYOUT_ICON_GROUP: u16 = 1020;
const LAYOUT_GRADIENT: u16 = 1021;

fn fail<T>(msg: impl Into<String>) -> Result<T, String> {
    Err(msg.into())
}

/// The appearances a document is compiled for: the stack and groups of
/// each, keyed by its value (light is UIAppearanceLight, 4, for iOS and
/// NSAppearanceNameAqua, 8, for macOS).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Appearance {
    Light,
    Dark,
    Tinted,
}

impl Appearance {
    pub const ALL: [Appearance; 3] = [Appearance::Light, Appearance::Dark, Appearance::Tinted];

    fn name(self) -> &'static str {
        match self {
            Appearance::Light => "light",
            Appearance::Dark => "dark",
            Appearance::Tinted => "tinted",
        }
    }

    pub fn value(self, mac: bool) -> u16 {
        match self {
            Appearance::Light if mac => 8,
            Appearance::Light => 4,
            Appearance::Dark => 1,
            Appearance::Tinted => 10,
        }
    }
}

// --- Colours ---------------------------------------------------------------------

/// A colour as icon.json writes it, `<space>:<components>`: the space's code
/// in a colour rendition and the components.
#[derive(Clone, PartialEq, Debug)]
pub struct Color {
    pub space: u32,
    /// Stored as single-precision floats, widened to doubles.
    pub components: Vec<f64>,
}

/// Colour spaces by name: their code, and whether they are grey.
const SPACES: [(&str, u32, bool); 5] = [("srgb", 1, false), ("gray", 2, true), ("display-p3", 3, false), ("extended-srgb", 4, false), ("extended-gray", 6, true)];

fn color(spec: &str) -> Result<Color, String> {
    let bad = || format!("the colour {spec:?} is not supported by this actool");
    let (space, rest) = spec.split_once(':').ok_or_else(bad)?;
    let &(_, code, gray) = SPACES.iter().find(|s| s.0 == space).ok_or_else(bad)?;
    let components: Vec<f64> = rest.split(',').map(|v| v.parse::<f64>().map_err(|_| bad()).map(thousandths)).collect::<Result<_, _>>()?;
    if components.len() != if gray { 2 } else { 4 } || components.iter().any(|c| !c.is_finite()) {
        return Err(bad());
    }
    Ok(Color { space: code, components })
}

/// A component as Xcode keeps it: to three decimal places, as `%.3f` rounds
/// (an exact half to even: 0.0625 is 0.062, 0.0025 a little over half,
/// 0.003; four probes).
fn thousandths(v: f64) -> f64 {
    format!("{v:.3}").parse().unwrap()
}

impl Color {
    fn gray(white: f64, alpha: f64, space: u32) -> Color {
        Color { space, components: vec![white, alpha] }
    }

    pub fn alpha(&self) -> f64 {
        *self.components.last().unwrap()
    }

    /// Its components as a colour rendition stores them.
    fn stored(&self) -> Vec<f64> {
        self.components.iter().map(|&v| v as f32 as f64).collect()
    }

    fn with_alpha(&self, alpha: f64) -> Color {
        let mut c = self.clone();
        *c.components.last_mut().unwrap() = alpha;
        c
    }

    /// The colour in Display P3 and in sRGB (gamma-encoded, unclamped).
    fn rgb(&self) -> ([f64; 3], [f64; 3]) {
        let c = &self.components;
        match self.space {
            3 => {
                let p3 = [c[0], c[1], c[2]];
                (p3, convert(&P3_TO_SRGB, &p3))
            }
            // Gray Gamma 2.2: linear light, then sRGB's curve.
            2 => {
                let s = encode(c[0].max(0.0).powf(2.2));
                ([s; 3], [s; 3])
            }
            6 => ([c[0]; 3], [c[0]; 3]),
            _ => {
                let s = [c[0], c[1], c[2]];
                (convert(&SRGB_TO_P3, &s), s)
            }
        }
    }

    /// HSL lightness in Display P3: what Xcode tells a light colour from a
    /// dark one by (`LIGHT`).
    fn lightness(&self) -> f64 {
        let (p3, _) = self.rgb();
        let max = p3.iter().cloned().fold(f64::MIN, f64::max);
        let min = p3.iter().cloned().fold(f64::MAX, f64::min);
        (max + min) / 2.0
    }

    /// Straight sRGB components for drawing, clamped.
    fn srgb8(&self) -> [f32; 4] {
        let (_, s) = self.rgb();
        [s[0] as f32, s[1] as f32, s[2] as f32, self.alpha() as f32].map(|v| v.clamp(0.0, 1.0))
    }
}

fn decode(c: f64) -> f64 {
    let a = c.abs();
    let v = if a <= 0.04045 { a / 12.92 } else { ((a + 0.055) / 1.055).powf(2.4) };
    v.copysign(c)
}

fn encode(c: f64) -> f64 {
    let a = c.abs();
    let v = if a <= 0.0031308 { a * 12.92 } else { 1.055 * a.powf(1.0 / 2.4) - 0.055 };
    v.copysign(c)
}

/// sRGB to Display P3 (both D65, sRGB's curve), through linear light.
const SRGB_TO_P3: [[f64; 3]; 3] = [[0.822462, 0.177538, 0.0], [0.033194, 0.966806, 0.0], [0.017083, 0.072397, 0.910520]];
const P3_TO_SRGB: [[f64; 3]; 3] = [[1.224940, -0.224940, 0.0], [-0.042057, 1.042057, 0.0], [-0.019638, -0.078636, 1.098274]];

fn convert(m: &[[f64; 3]; 3], c: &[f64; 3]) -> [f64; 3] {
    let l = c.map(decode);
    [0, 1, 2].map(|i| encode(m[i][0] * l[0] + m[i][1] * l[1] + m[i][2] * l[2]))
}

/// Colours at least this light (HSL lightness in Display P3) are light:
/// D9D9D9 is, D8D8D8 isn't; FFC0C0 and B2FFB2 are, FFB3B3 and FFFF00
/// aren't (85 probes, 40 of them within 0.0015 of it).
const LIGHT: f64 = 0.85;
/// Backgrounds at least this light (the same lightness, averaged over a
/// gradient's colours) are light enough for a light layer to take their
/// colour in dark (28 probes).
const LIGHT_BACKGROUND: f64 = 0.2;
/// A background lighter than this is white (81 icons of our own: a grey of 0.99 isn't, one of 0.991 is, nor is 1, 0.98, 1, at 0.9896, but
/// 1, 1, 0.98 is, at 0.9909). The last digits leave 0.99 itself on its side.
const WHITE: f64 = 0.99 + 1e-6;
/// How close to a threshold a colour converted to Display P3 may come
/// before this actool refuses to decide: its conversion may round apart
/// from ColorSync's (the 40 probes near `LIGHT` all fell on the side this
/// conversion puts them, the nearest 0.00009 away).
const LIGHT_MARGIN: f64 = 0.0001;

/// Whether a lightness is at least `threshold`, or None when too close to
/// call for a colour that isn't Display P3's own.
fn at_least(c: &Color, l: f64, threshold: f64) -> Option<bool> {
    (c.space == 3 || (l - threshold).abs() >= LIGHT_MARGIN).then_some(l >= threshold)
}

/// Whether every one of `colors` is light; an error when that depends on
/// one too close to call.
fn all_light(colors: &[Color]) -> Result<bool, String> {
    let calls: Vec<Option<bool>> = colors.iter().map(|c| at_least(c, c.lightness(), LIGHT)).collect();
    if calls.contains(&Some(false)) {
        return Ok(false);
    }
    if calls.contains(&None) {
        return fail("a colour too close to Xcode's threshold of light to tell, which this actool doesn't");
    }
    Ok(true)
}

/// A gradient's orientation: start and stop in unit coordinates.
#[derive(Clone, PartialEq, Debug)]
struct Orientation([f32; 4]);

impl Default for Orientation {
    fn default() -> Self {
        Orientation([0.5, 0.0, 0.5, 1.0])
    }
}

/// A fill as icon.json writes it.
#[derive(Clone, PartialEq, Debug)]
enum Fill {
    Solid(Color),
    /// A gradient Xcode derives from one colour (kind 0).
    Automatic(Color, Orientation),
    /// Two colours (kind 1).
    Linear(Vec<Color>, Orientation),
    SystemLight,
    SystemDark,
}

/// A fill as the glass composite takes it: the stop colour, a gradient's bottom stop, how it runs and which way, and the
/// opacities of the two.
type GlassStops = ([f64; 3], Option<([f64; 3], crate::glass::Ramp, [f32; 4])>, [f64; 2]);

/// What a layer's paints are drawn as: in sRGB, as the greys Tintable draws them in, or in Display P3 for a layer-colour shadow.
#[derive(Clone, Copy, PartialEq)]
enum Ink {
    Srgb,
    Grey,
    P3,
}

/// A document colour's components as they are drawn from: its own in Display P3, and sRGB's for any other.
fn written(c: &Color) -> [String; 3] {
    // a grey is drawn as sRGB's of the same number, though its rendition says gamma 2.2 (0.6 is 153)
    if c.space == 2 { [c.components[0]; 3] } else if c.space == 3 { c.rgb().0 } else { c.rgb().1 }.map(|v| format!("{v:.5}"))
}

impl Fill {
    /// Its colours that lie so near a step of the filter's that another rounding would draw them a level or two off, as the
    /// document's components.
    fn beside_a_step(&self, grey: bool) -> Vec<String> {
        use crate::glass::{automatic, beside_a_step, p3_grey_off, p3_stop_off};
        let drawn = |p: [f64; 3], off: f64| if grey { p3_grey_off(p, off) } else { p3_stop_off(p, off) };
        let near = |c: &Color| {
            let s = written(c);
            let s = [s[0].as_str(), s[1].as_str(), s[2].as_str()];
            if matches!(self, Fill::Automatic(..)) { beside_a_step(s, c.space == 3, |p, off| automatic(p, |p| drawn(p, off))) } else { beside_a_step(s, c.space == 3, drawn) }
        };
        if matches!(self, Fill::SystemLight | Fill::SystemDark) {
            return Vec::new();
        }
        self.stops().iter().filter(|c| near(c)).map(|c| written(c).join(",")).collect()
    }

    /// What a fill is drawn with.
    fn glass_stops(&self, ink: Ink) -> GlassStops {
        use crate::glass::{automatic, document_colour, p3_grey, p3_stop, Ramp};
        let document = |c: &Color| {
            let s = written(c);
            document_colour([s[0].as_str(), s[1].as_str(), s[2].as_str()], c.space == 3)
        };
        let drawn = |p: [f64; 3]| match ink {
            Ink::Srgb => p3_stop(p),
            Ink::Grey => p3_grey(p),
            Ink::P3 => p.map(|v| v.clamp(0.0, 1.0)),
        };
        let alphas = self.stops();
        let alphas = [alphas[0].alpha(), alphas[alphas.len() - 1].alpha()];
        match self {
            Fill::Solid(c) => (drawn(document(c)), None, alphas),
            Fill::Automatic(c, o) => {
                let (top, bottom, light) = automatic(document(c), drawn);
                (top, Some((bottom, Ramp::Automatic { light }, o.0)), alphas)
            }
            Fill::Linear(..) | Fill::SystemLight | Fill::SystemDark => {
                let stops = self.stops();
                let o = if let Fill::Linear(_, o) = self { o.clone() } else { Orientation::default() };
                (drawn(document(&stops[0])), Some((drawn(document(&stops[1])), Ramp::Even, o.0)), alphas)
            }
        }
    }

    fn stops(&self) -> Vec<Color> {
        match self {
            Fill::Solid(c) | Fill::Automatic(c, _) => vec![c.clone()],
            Fill::Linear(cs, _) => cs.clone(),
            Fill::SystemLight => system_light(),
            Fill::SystemDark => system_dark(),
        }
    }

    fn is_light(&self) -> Result<bool, String> {
        match self {
            Fill::SystemLight => Ok(true),
            Fill::SystemDark => Ok(false),
            _ => all_light(&self.stops()),
        }
    }

    /// Whether a background of one colour is white to the highlights over it, which are then weaker, and the icon's edge, which is then
    /// dark: its lightness is over `WHITE`.
    fn is_white(&self) -> bool {
        self.stops().iter().any(|c| c.lightness() > WHITE)
    }

    /// Whether a background is light enough for light layers to take its
    /// colour in dark: its colours' lightness, averaged.
    fn is_light_background(&self) -> Result<bool, String> {
        let stops = self.stops();
        let l = stops.iter().map(Color::lightness).sum::<f64>() / stops.len() as f64;
        let exact = stops.iter().all(|c| c.space == 3) || matches!(self, Fill::SystemLight | Fill::SystemDark);
        if !exact && (l - LIGHT_BACKGROUND).abs() < LIGHT_MARGIN {
            return fail("a background too close to Xcode's threshold of light to tell, which this actool doesn't");
        }
        Ok(l >= LIGHT_BACKGROUND)
    }

    /// Whether the edge has the light line of a dark icon: every colour of the background is dark, where `is_light_background` goes by
    /// their average (a gradient of 0.24 and 0.08 has none, one of 0.14 and 0.08 has).
    fn is_dark_throughout(&self) -> Result<bool, String> {
        let mut dark = true;
        for c in self.stops() {
            match at_least(&c, c.lightness(), LIGHT_BACKGROUND) {
                Some(light) => dark &= !light,
                None if matches!(self, Fill::SystemLight | Fill::SystemDark) => dark &= c.lightness() < LIGHT_BACKGROUND,
                None => return fail("a background too close to Xcode's threshold of light to tell, which this actool doesn't"),
            }
        }
        Ok(dark)
    }
}

fn system_light() -> Vec<Color> {
    vec![Color::gray(1.0, 1.0, 2), Color::gray(0.925, 1.0, 2)]
}

fn system_dark() -> Vec<Color> {
    vec![Color::gray(0.192, 1.0, 2), Color::gray(0.078, 1.0, 2)]
}

fn orientation(v: &Map<String, Value>) -> Result<Orientation, String> {
    let Some(o) = v.get("orientation") else { return Ok(Orientation::default()) };
    let point = |k: &str| -> Result<[f32; 2], String> {
        let p = o.get(k).and_then(Value::as_object).ok_or("a gradient's orientation needs a start and a stop")?;
        if p.keys().any(|k| k != "x" && k != "y") {
            return fail("a gradient orientation with other keys is not supported by this actool");
        }
        let n = |k: &str| p.get(k).and_then(Value::as_f64).map(|v| v as f32).ok_or("a gradient's orientation needs x and y");
        Ok([n("x")?, n("y")?])
    };
    if o.as_object().is_none_or(|o| o.keys().any(|k| k != "start" && k != "stop")) {
        return fail("a gradient orientation with other keys is not supported by this actool");
    }
    let (s, e) = (point("start")?, point("stop")?);
    Ok(Orientation([s[0], s[1], e[0], e[1]]))
}

/// A fill value; `None` for `automatic` (resolved where it is used) and `none`, which is as `automatic` for a background (one probe).
fn fill(v: &Value) -> Result<Option<Fill>, String> {
    match v {
        Value::String(s) => match s.as_str() {
            "automatic" | "none" => Ok(None),
            "system-light" => Ok(Some(Fill::SystemLight)),
            "system-dark" => Ok(Some(Fill::SystemDark)),
            other => fail(format!("the fill {other:?} is not supported by this actool")),
        },
        Value::Object(o) => {
            let only = |keys: &[&str]| o.keys().all(|k| keys.contains(&k.as_str()));
            if let Some(s) = o.get("solid").and_then(Value::as_str) {
                if !only(&["solid"]) {
                    return fail("a solid fill with other keys is not supported by this actool");
                }
                Ok(Some(Fill::Solid(color(s)?)))
            } else if let Some(s) = o.get("automatic-gradient").and_then(Value::as_str) {
                if !only(&["automatic-gradient", "orientation"]) {
                    return fail("an automatic gradient with other keys is not supported by this actool");
                }
                Ok(Some(Fill::Automatic(color(s)?, orientation(o)?)))
            } else if let Some(list) = o.get("linear-gradient").and_then(Value::as_array) {
                if !only(&["linear-gradient", "orientation"]) {
                    return fail("a linear gradient with other keys is not supported by this actool");
                }
                let colors: Vec<Color> = list.iter().map(|c| c.as_str().ok_or("a gradient colour should be a string").map_err(String::from).and_then(color)).collect::<Result<_, _>>()?;
                if colors.len() != 2 {
                    return fail("linear gradients of other than two colours are not supported by this actool");
                }
                Ok(Some(Fill::Linear(colors, orientation(o)?)))
            } else {
                fail(format!("the fill {v} is not supported by this actool"))
            }
        }
        _ => fail(format!("the fill {v} is not supported by this actool")),
    }
}

// --- Specializations -----------------------------------------------------------

/// The platform a document is compiled for: the idioms its specializations
/// may name, least specific first.
#[derive(Clone, Copy)]
pub struct Platform {
    pub mac: bool,
}

impl Platform {
    /// How specific an idiom is for this platform: `square` (iOS and
    /// macOS) under the platform's own name; None for another platform's.
    fn idiom_rank(self, idiom: &str) -> Result<Option<u8>, String> {
        match idiom {
            "square" => Ok(Some(1)),
            "iOS" if !self.mac => Ok(Some(2)),
            "macOS" if self.mac => Ok(Some(2)),
            "iOS" | "macOS" | "watchOS" => Ok(None),
            other => fail(format!("the idiom {other:?} is not supported by this actool")),
        }
    }
}

/// What a property resolves to for an appearance.
struct Resolved<'a> {
    value: Option<&'a Value>,
    /// Whether that came from a specialization for that appearance.
    for_appearance: bool,
}

/// A property's value for an appearance: the plain key, or else the
/// specialization most specific to the platform's idiom (its own name over
/// `square` over none) and then to the appearance, the last of equals
/// (probes of each).
fn resolve<'a>(o: &'a Map<String, Value>, key: &str, appearance: Appearance, platform: Platform) -> Result<Resolved<'a>, String> {
    let specs_key = format!("{key}-specializations");
    let plain = o.get(key);
    let Some(specs) = o.get(&specs_key) else { return Ok(Resolved { value: plain, for_appearance: false }) };
    if plain.is_some() {
        // Xcode takes the plain key and ignores the specializations (18 probes, of every key but image-name).
        return Ok(Resolved { value: plain, for_appearance: false });
    }
    let specs = specs.as_array().ok_or_else(|| format!("{specs_key} should be a list"))?;
    let mut best: Option<((u8, bool), &Value)> = None;
    for s in specs {
        let s = s.as_object().ok_or_else(|| format!("{specs_key} should be a list of objects"))?;
        if s.keys().any(|k| !["appearance", "idiom", "value"].contains(&k.as_str())) {
            return fail(format!("a specialization with other keys than appearance, idiom and value is not supported by this actool ({specs_key})"));
        }
        let value = s.get("value").ok_or_else(|| format!("{specs_key}: a specialization without a value"))?;
        let idiom = match s.get("idiom") {
            None => Some(0),
            Some(i) => platform.idiom_rank(i.as_str().ok_or("an idiom should be a string")?)?,
        };
        let matches_appearance = match s.get("appearance") {
            None => Some(false),
            Some(a) => {
                let a = a.as_str().ok_or("an appearance should be a string")?;
                if !["light", "dark", "tinted"].contains(&a) {
                    return fail(format!("the appearance {a:?} is not supported by this actool"));
                }
                (a == appearance.name()).then_some(true)
            }
        };
        let (Some(idiom), Some(specific)) = (idiom, matches_appearance) else { continue };
        if best.is_none_or(|(rank, _)| (idiom, specific) >= rank) {
            best = Some(((idiom, specific), value));
        }
    }
    Ok(Resolved { value: best.map(|b| b.1), for_appearance: best.is_some_and(|b| b.0 .1) })
}

fn as_f32(v: &Value, what: &str) -> Result<f32, String> {
    v.as_f64().map(|v| v as f32).ok_or_else(|| format!("{what} should be a number"))
}

fn as_bool(v: &Value, what: &str) -> Result<bool, String> {
    v.as_bool().ok_or_else(|| format!("{what} should be true or false"))
}

/// A placement: a scale about the canvas centre, then a translation.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Position {
    scale: f64,
    tx: f64,
    ty: f64,
}

impl Default for Position {
    fn default() -> Self {
        Position { scale: 1.0, tx: 0.0, ty: 0.0 }
    }
}

fn position(v: Option<&Value>) -> Result<Position, String> {
    let Some(v) = v else { return Ok(Position::default()) };
    let o = v.as_object().ok_or("a position should be an object")?;
    if o.keys().any(|k| k != "scale" && k != "translation-in-points") {
        return fail("a position with other keys is not supported by this actool");
    }
    let scale = o.get("scale").map(|s| s.as_f64().ok_or("a position's scale should be a number")).transpose()?.unwrap_or(1.0);
    let (tx, ty) = match o.get("translation-in-points").and_then(Value::as_array).map(Vec::as_slice) {
        None => (0.0, 0.0),
        Some([x, y]) => (x.as_f64().ok_or("a translation should be numbers")?, y.as_f64().ok_or("a translation should be numbers")?),
        Some(_) => return fail("a position's translation-in-points should be two numbers"),
    };
    Ok(Position { scale, tx, ty })
}

/// Blend modes by name: CGBlendMode's values, the ones Xcode accepts.
const BLEND_MODES: [(&str, u32); 10] = [
    ("normal", 0),
    ("multiply", 1),
    ("screen", 2),
    ("overlay", 3),
    ("darken", 4),
    ("lighten", 5),
    ("soft-light", 8),
    ("hard-light", 9),
    ("plus-darker", 26),
    ("plus-lighter", 27),
];

/// The one that no icon of ours had on glass before the rules were settled.
const SOFT_LIGHT: u32 = 8;

fn blend_mode(o: &Map<String, Value>, a: Appearance, p: Platform) -> Result<u32, String> {
    match resolve(o, "blend-mode", a, p)?.value {
        None => Ok(0),
        Some(v) => {
            let name = v.as_str().ok_or("a blend mode should be a string")?;
            BLEND_MODES.iter().find(|m| m.0 == name).map(|m| m.1).ok_or_else(|| format!("the blend mode {name:?} is not supported by this actool"))
        }
    }
}

/// Keys of a document, a group and a layer, and the ones Xcode was seen to
/// ignore (those are refused anywhere else).
const DOCUMENT_KEYS: [&str; 6] = ["fill", "fill-specializations", "groups", "supported-platforms", "features", "color-space-for-untagged-svg-colors"];
const GROUP_KEYS: [&str; 25] = [
    "refractivity",
    "refractivity-specializations",
    "blend-mode-specializations",
    "layers",
    "name",
    "hidden",
    "hidden-specializations",
    "opacity",
    "opacity-specializations",
    "blend-mode",
    "lighting",
    "lighting-specializations",
    "blur-material",
    "blur-material-specializations",
    "specular",
    "specular-specializations",
    "translucency",
    "translucency-specializations",
    "shadow",
    "shadow-specializations",
    "position",
    "position-specializations",
    // Ignored by Xcode (one probe each).
    "fill",
    "fill-specializations",
    "supported-platforms",
];
const LAYER_KEYS: [&str; 20] = [
    "blend-mode-specializations",
    "image-name",
    "image-name-specializations",
    "name",
    "hidden",
    "hidden-specializations",
    "glass",
    "glass-specializations",
    "opacity",
    "opacity-specializations",
    "blend-mode",
    "fill",
    "fill-specializations",
    "position",
    "position-specializations",
    // Ignored by Xcode (one probe each).
    "shadow",
    "translucency",
    "specular",
    "blur-material",
    "supported-platforms",
];

fn check_keys(o: &Map<String, Value>, allowed: &[&str], what: &str) -> Result<(), String> {
    match o.keys().find(|k| !allowed.contains(&k.as_str())) {
        Some(k) => fail(format!("{what}'s {k:?} is not supported by this actool")),
        None => Ok(()),
    }
}

// --- The document ----------------------------------------------------------------

/// A layer as an appearance shows it.
#[derive(Clone, Debug)]
struct LayerLook {
    hidden: bool,
    blend: u32,
    opacity: f32,
    glass: bool,
    fill: Option<Fill>,
    /// Whether that fill was given for this appearance.
    fill_for_appearance: bool,
    /// Whether its opacity or its blend mode was given for this appearance, whatever the value.
    mixed_for_appearance: bool,
    position: Position,
}

impl LayerLook {
    /// Whether the layer, if light, takes the icon's fill in dark: it doesn't when it is given a fill, an opacity or a blend mode for
    /// dark, or its group one of the last two, whatever the values (probes that change one of them at a time; a fill of `automatic`,
    /// glass, blurs, `hidden`, position and what is given for the other appearances don't count).
    fn takes_icons_fill(&self, group: &GroupLook) -> bool {
        !self.fill_for_appearance && !self.mixed_for_appearance && !group.mixed_for_appearance
    }
}

struct Layer {
    image: String,
    looks: [LayerLook; 3],
}

#[derive(Clone, Debug)]
struct GroupLook {
    hidden: bool,
    blend: u32,
    opacity: f32,
    /// Whether its opacity or its blend mode was given for this appearance, whatever the value.
    mixed_for_appearance: bool,
    lighting: u32,
    blur: f32,
    specular: bool,
    /// 1 for a highlight inside, 2 for one outside.
    specular_place: u32,
    /// Strength and depth.
    refractivity: [f32; 2],
    translucency: f32,
    shadow_kind: u32,
    shadow_opacity: f32,
    position: Position,
}

/// An image `Document::render_glass` draws, and for the Tintable one its grey.
pub struct GlassImage {
    pub image: Rgba,
    pub grey: Option<Grey>,
}

/// A Tintable image in grey, as Xcode stores one grey throughout.
pub struct Grey {
    /// The furthest apart any pixel's channels are, in the 16-bit sRGB image (of 65,535).
    pub off: u16,
    /// Each pixel's half code. (The 8-bit image beside it is the colour one's green.)
    pub halves: Vec<u16>,
}

impl Grey {
    /// Whether Xcode stores the image in grey, None where that isn't settled: every probe grey in all of its pixels is, none
    /// more than 143 off is, and of those between some are (docs/clean-room/icon-renderer.md).
    pub fn stored(&self) -> Option<bool> {
        match self.off {
            0 => Some(true),
            1..=150 => None,
            _ => Some(false),
        }
    }
}

/// A group's inputs of the glass composite (`Document::render_glass`).
struct GlassGroup {
    origin: (usize, usize),
    /// The first row and the height of its layers' own bounds, not rounded: what the body's weight is measured along.
    rows: (f64, f64),
    width: usize,
    height: usize,
    raster: Vec<u8>,
    /// The raster without the pictures that hide nothing of the icon's hairline, where it has any.
    cover: Option<Vec<u8>>,
    field: Vec<u8>,
    shadow: Vec<u8>,
    colour_shadow: Option<Vec<[f64; 4]>>,
    translucency: f64,
    shadow_opacity: f64,
    /// Its own opacity: of its shadow, its image and its light alike.
    opacity: f64,
    blend: u32,
    /// How much its glass blurs what is below it.
    blur: Option<f64>,
    /// The first pixel of its layers and the one after their last, across and down: they may lie off the canvas.
    reach: [[i32; 2]; 2],
    /// Whether the 2x2 blocks its glass's mask is smoothed by begin at an odd pixel, across and down: at the corner of the glass, or at the
    /// margin around the icon, one pixel out, where the glass reaches the icon's edge.
    odd: [bool; 2],
    flat: bool,
    specular: bool,
}

struct Group {
    name: String,
    looks: [GroupLook; 3],
    layers: Vec<Layer>,
}

impl Group {
    /// Whether an appearance shows any of it.
    fn shown(&self, appearance: Appearance) -> bool {
        let k = Appearance::ALL.iter().position(|a| *a == appearance).unwrap();
        !self.looks[k].hidden && self.layers.iter().any(|l| !l.looks[k].hidden)
    }
}

/// An image a layer shows: an SVG (a Vector rendition) or a PNG.
struct Image {
    /// Its name in the document's Assets folder.
    file: String,
    /// Its facet, "<name>_Assets/<file without extension>".
    facet: String,
    width: f64,
    height: f64,
    data: Vec<u8>,
    svg: bool,
    /// Whether every colour it paints is light (SVGs only).
    light: bool,
    /// Whether it has no transparency (PNGs only).
    opaque: bool,
}

pub struct Document {
    name: String,
    platform: Platform,
    /// The background's fill for the light (and tinted) appearance.
    fill: Fill,
    /// For the dark appearance, and whether Xcode chose it (system-dark,
    /// unless the document names one).
    dark_fill: Fill,
    dark_automatic: bool,
    /// Whether its SVGs' colours without a colour space are marked Display P3.
    svg_p3: bool,
    groups: Vec<Group>,
    images: Vec<Image>,
}

fn per_appearance<T>(f: impl Fn(Appearance) -> Result<T, String>) -> Result<[T; 3], String> {
    Ok([f(Appearance::Light)?, f(Appearance::Dark)?, f(Appearance::Tinted)?])
}

/// A group's name as its facet has it: letters, digits, spaces, `.` and
/// `-` kept, every other character `_` (one per character).
fn sanitized(name: &str) -> Result<String, String> {
    name.chars()
        .map(|c| match c {
            'A'..='Z' | 'a'..='z' | '0'..='9' | ' ' | '.' | '-' => Ok(c),
            c if (c as u32) < 0x10000 => Ok('_'),
            _ => fail(format!("the name {name:?}: characters outside the Basic Multilingual Plane are not supported by this actool")),
        })
        .collect()
}

pub fn read(doc: &Path, name: &str, platform: Platform) -> Result<Document, String> {
    let json_path = doc.join("icon.json");
    let bytes = std::fs::read(&json_path).map_err(|e| format!("{}: {e}", json_path.display()))?;
    let json: Value = serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", json_path.display()))?;
    let at = |e: String| format!("{}: {e}", json_path.display());
    read_json(doc, name, platform, &json).map_err(at)
}

fn read_json(doc: &Path, name: &str, platform: Platform, json: &Value) -> Result<Document, String> {
    if name.is_empty() || name.chars().any(|c| !(c.is_ascii_alphanumeric() || "_-.".contains(c))) {
        return fail(format!("the icon name {name:?} is not supported by this actool"));
    }
    let root = json.as_object().ok_or("icon.json should be an object")?;
    check_keys(root, &DOCUMENT_KEYS, "the document")?;

    // What the document says it uses: no part of the output (four probes), but Xcode refuses a name it doesn't know.
    if let Some(features) = root.get("features") {
        for f in features.as_array().ok_or("features should be a list")? {
            if !f.as_str().is_some_and(|f| ["specular-location", "refractivity"].contains(&f)) {
                return fail(format!("the feature {f} is not supported by this actool"));
            }
        }
    }
    // Recorded with each SVG; Xcode's flattened images are the same with and without (six documents), and it refuses other names.
    let svg_p3 = match root.get("color-space-for-untagged-svg-colors") {
        None => false,
        Some(v) if v.as_str() == Some("display-p3") => true,
        Some(v) => return fail(format!("the colour space {v} for untagged SVG colours is not supported by this actool")),
    };

    // The background: for light (tinted takes light's: Xcode ignores a
    // tinted specialization), and for dark, where Xcode uses system-dark
    // unless the document names a fill for dark, or system-dark for all.
    let light = resolve(root, "fill", Appearance::Light, platform)?;
    let fill_value = match light.value {
        None => Some(Fill::Solid(Color::gray(1.0, 1.0, 6))),
        Some(v) => self::fill(v)?,
    };
    let fill_light = fill_value.unwrap_or(Fill::SystemLight);
    let dark = resolve(root, "fill", Appearance::Dark, platform)?;
    // Only a fill given for dark is the document's choice: system-dark as
    // the default value, with light given its own, is still Xcode's (one of
    // the holdout's documents).
    let (dark_fill, dark_automatic) = match (dark.for_appearance, dark.value.map(self::fill).transpose()?.flatten()) {
        (true, Some(f)) => (f, false),
        _ => (Fill::SystemDark, true),
    };

    let mut groups = Vec::new();
    let mut images: Vec<Image> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    for g in root.get("groups").and_then(Value::as_array).ok_or("a document needs groups")? {
        let g = g.as_object().ok_or("a group should be an object")?;
        check_keys(g, &GROUP_KEYS, "a group")?;
        let looks = per_appearance(|a| group_look(g, a, platform))?;
        match (looks[0].hidden, looks[1].hidden, looks[2].hidden) {
            (true, true, true) => continue,
            // Hidden in some appearances only: kept, with no opacity there (ten probes).
            _ => {}
        }
        let mut layers = Vec::new();
        for l in g.get("layers").and_then(Value::as_array).ok_or("a group needs layers")? {
            let l = l.as_object().ok_or("a layer should be an object")?;
            check_keys(l, &LAYER_KEYS, "a layer")?;
            let looks = per_appearance(|a| layer_look(l, a, platform))?;
            // A layer that adds nothing in any appearance, hidden or fully
            // transparent without glass, is left out, image and all; fully
            // transparent with glass, it is kept for its glass (28 probes:
            // hidden and opacity by appearance and idiom, glass on and off).
            if looks.iter().all(|l| l.hidden || (l.opacity == 0.0 && !l.glass)) {
                continue;
            }
            let image_names = per_appearance(|a| {
                let r = resolve(l, "image-name", a, platform)?;
                r.value.and_then(Value::as_str).map(str::to_string).ok_or_else(|| "a layer without an image is not supported by this actool".to_string())
            })?;
            if image_names[1] != image_names[0] || image_names[2] != image_names[0] {
                return fail("a layer showing different images by appearance is not supported by this actool");
            }
            let file = image_names[0].clone();
            if !images.iter().any(|i| i.file == file) {
                images.push(image(doc, name, &file)?);
            }
            layers.push(Layer { image: file, looks });
        }
        // A group left with no layers is left out too (one probe).
        if layers.is_empty() {
            continue;
        }
        if looks.iter().all(|l| l.opacity == 0.0) {
            return fail("a fully transparent group is not supported by this actool");
        }
        // Names, made unique in order: "Group", then "Group 2" and so on
        // (a name taken goes to the first; four probes).
        let base = match g.get("name") {
            None => "Group".to_string(),
            Some(n) => {
                let n = n.as_str().ok_or("a group's name should be a string")?;
                if n.is_empty() {
                    return fail("a group with an empty name is not supported by this actool");
                }
                sanitized(n)?
            }
        };
        let mut unique = base.clone();
        let mut k = 2;
        while names.contains(&unique) {
            unique = format!("{base} {k}");
            k += 1;
        }
        names.push(unique.clone());

        groups.push(Group { name: unique, looks, layers });
    }
    for (i, a) in images.iter().enumerate() {
        if images[..i].iter().any(|b| b.facet == a.facet) {
            return fail(format!("two images named {} are not supported by this actool", a.facet));
        }
    }
    Ok(Document { name: name.to_string(), platform, fill: fill_light, dark_fill, dark_automatic, svg_p3, groups, images })
}

/// The opacity of a group or a layer; Xcode's actool ends with an error on one outside 0 to 1.
fn share(v: &Value) -> Result<f32, String> {
    match as_f32(v, "opacity")? {
        v if v > 1.0 => Err("opacity is too large.".into()),
        v if v < 0.0 => Err("opacity is too small.".into()),
        v => Ok(v),
    }
}

fn group_look(g: &Map<String, Value>, a: Appearance, p: Platform) -> Result<GroupLook, String> {
    let r = |k: &str| resolve(g, k, a, p).map(|r| r.value);
    let hidden = r("hidden")?.map(|v| as_bool(v, "hidden")).transpose()?.unwrap_or(false);
    let opacity = resolve(g, "opacity", a, p)?;
    let mixed_for_appearance = opacity.for_appearance || resolve(g, "blend-mode", a, p)?.for_appearance;
    let opacity = opacity.value.map(share).transpose()?.unwrap_or(1.0);
    let lighting = match r("lighting")?.map(|v| v.as_str().ok_or("lighting should be a string")).transpose()? {
        None | Some("individual") => 2,
        Some("combined") => 0,
        Some(other) => return fail(format!("the lighting {other:?} is not supported by this actool")),
    };
    let blur = match r("blur-material")? {
        None | Some(Value::Null) => 0.0,
        Some(v) => as_f32(v, "blur-material")?,
    };
    // Where the highlight lies is recorded only: Xcode's flattened images are those of `true` (three probes).
    let (specular, specular_place) = match r("specular")? {
        None => (true, 0),
        Some(v) => match v.as_str() {
            Some("inside") => (true, 1),
            Some("outside") => (true, 2),
            _ => (as_bool(v, "specular")?, 0),
        },
    };
    // Recorded only, too, and only where enabled (seven probes).
    let refractivity = match r("refractivity")? {
        None => [0.0; 2],
        Some(v) => {
            let o = v.as_object().ok_or("refractivity should be an object")?;
            if o.keys().any(|k| !["enabled", "depth", "strength"].contains(&k.as_str())) {
                return fail("refractivity with other keys is not supported by this actool");
            }
            let number = |k: &str| as_f32(o.get(k).ok_or_else(|| format!("refractivity needs {k}"))?, "a refractivity");
            let values = [number("strength")?, number("depth")?];
            if as_bool(o.get("enabled").ok_or("refractivity needs enabled")?, "refractivity's enabled")? { values } else { [0.0; 2] }
        }
    };
    // Absent, translucency is 0.3 (one probe); disabled, 0.
    let translucency = match r("translucency")? {
        None => 0.3,
        Some(v) => {
            let o = v.as_object().ok_or("translucency should be an object")?;
            if o.keys().any(|k| k != "enabled" && k != "value") {
                return fail("translucency with other keys is not supported by this actool");
            }
            let enabled = as_bool(o.get("enabled").ok_or("translucency needs enabled")?, "translucency's enabled")?;
            let value = as_f32(o.get("value").ok_or("translucency needs a value")?, "translucency's value")?;
            if enabled { value } else { 0.0 }
        }
    };
    let (shadow_kind, shadow_opacity) = match r("shadow")? {
        None => (3, 0.5),
        Some(v) => {
            let o = v.as_object().ok_or("a shadow should be an object")?;
            if o.keys().any(|k| k != "kind" && k != "opacity") {
                return fail("a shadow with other keys is not supported by this actool");
            }
            let kind = match o.get("kind").and_then(Value::as_str).ok_or("a shadow needs a kind")? {
                "none" => 0,
                "layer-color" => 2,
                "neutral" => 3,
                other => return fail(format!("the shadow {other:?} is not supported by this actool")),
            };
            (kind, as_f32(o.get("opacity").ok_or("a shadow needs an opacity")?, "a shadow's opacity")?)
        }
    };
    Ok(GroupLook { hidden, blend: blend_mode(g, a, p)?, opacity, mixed_for_appearance, lighting, blur, specular, specular_place, refractivity, translucency, shadow_kind, shadow_opacity, position: position(r("position")?)? })
}

fn light_fill(l: &Map<String, Value>, p: Platform) -> Result<Option<Fill>, String> {
    resolve(l, "fill", Appearance::Light, p)?.value.map(self::fill).transpose().map(Option::flatten)
}

fn layer_look(l: &Map<String, Value>, a: Appearance, p: Platform) -> Result<LayerLook, String> {
    let r = |k: &str| resolve(l, k, a, p).map(|r| r.value);
    // "automatic" is no fill for light, and light's fill for the others
    // (three probes and two of the holdout's documents).
    let resolved = resolve(l, "fill", a, p)?;
    let (fill, fill_for_appearance) = match resolved.value {
        Some(Value::String(v)) if v == "automatic" && a != Appearance::Light => (light_fill(l, p)?, false),
        // "none" keeps a light layer from taking the background's fill in dark, for whichever appearance it is given (seven probes).
        Some(Value::String(v)) if v == "none" => (None, true),
        Some(v) => (self::fill(v)?, resolved.for_appearance),
        None => (None, false),
    };
    let opacity = resolve(l, "opacity", a, p)?;
    Ok(LayerLook {
        blend: blend_mode(l, a, p)?,
        hidden: r("hidden")?.map(|v| as_bool(v, "hidden")).transpose()?.unwrap_or(false),
        opacity: opacity.value.map(share).transpose()?.unwrap_or(1.0),
        mixed_for_appearance: opacity.for_appearance || resolve(l, "blend-mode", a, p)?.for_appearance,
        glass: r("glass")?.map(|v| as_bool(v, "glass")).transpose()?.unwrap_or(true),
        fill,
        fill_for_appearance,
        position: position(r("position")?)?,
    })
}

/// The image a layer names, from the document's Assets folder.
fn image(doc: &Path, name: &str, file: &str) -> Result<Image, String> {
    if file.contains('/') || file.starts_with('.') {
        return fail(format!("the image {file:?} is outside the document's Assets"));
    }
    let path = doc.join("Assets").join(file);
    let data = std::fs::read(&path).map_err(|_| format!("The layer image {file:?} does not exist."))?;
    let (stem, ext) = file.rsplit_once('.').unwrap_or((file, ""));
    let facet = format!("{name}_Assets/{}", sanitized(stem)?);
    match ext.to_ascii_lowercase().as_str() {
        "svg" => {
            if let Some(colour) = crate::pathraster::unread_colour(&data) {
                return fail(format!("{file}: the colour {colour:?} is not supported by this actool, which reads sRGB's and color(display-p3 r g b) with three numbers"));
            }
            let (width, height) = svg_size(&data).map_err(|e| format!("{file}: {e}"))?;
            let light = svg_is_light(&data).map_err(|e| format!("{file}: {e}"))?;
            Ok(Image { file: file.to_string(), facet, width, height, data, svg: true, light, opaque: false })
        }
        "png" => {
            if data.get(24) != Some(&8) {
                // Xcode keeps a 16-bit layer's wider colours too, beside it.
                return fail(format!("{file}: PNG layers of other than 8 bits a channel are not supported by this actool"));
            }
            crate::image::check_color_management(&data).map_err(|e| format!("{file}: {e}"))?;
            // A layer's size is its pixels', whatever resolution its PNG
            // gives (rules_apple's 90 dpi logo; 144 dpi, one probe).
            let img = crate::image::decode_png(&data)?;
            if img.width * img.height <= crate::stack::PACKING_AREA {
                return fail(format!("{file}: PNG layers small enough to pack are not supported by this actool"));
            }
            if crate::thumbnail::vanishes(&data, (img.width, img.height), CANVAS as usize) {
                return fail(format!("{file}: a PNG layer of {} by {} pixels is not supported by this actool: smaller, it would have no row or column left", img.width, img.height));
            }
            Ok(Image { file: file.to_string(), facet, width: img.width as f64, height: img.height as f64, data, svg: false, light: false, opaque: img.data.chunks_exact(4).all(|t| t[3] == 255) })
        }
        _ => fail(format!("{file}: only SVG and PNG layers are supported by this actool")),
    }
}

// --- SVGs ---------------------------------------------------------------------------

fn parse_svg(data: &[u8]) -> Result<roxmltree::Document<'_>, String> {
    let text = std::str::from_utf8(data).map_err(|_| "an SVG that isn't UTF-8 is not supported by this actool".to_string())?;
    crate::xml::check_depth(text).map_err(|e| format!("an SVG that is {e}"))?;
    roxmltree::Document::parse_with_options(text, roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() }).map_err(|e| format!("{e}"))
}

/// A length as Xcode reads an SVG's size: the number, whatever its unit
/// (`300pt` is 300), or that share of the view box (`50%`; six probes).
fn svg_length(v: &str, view_box: Option<f64>) -> Result<f64, String> {
    let v = v.trim();
    if let (Some(share), Some(of)) = (v.strip_suffix('%'), view_box) {
        return share.parse::<f64>().map(|p| of * p / 100.0).map_err(|_| format!("the SVG size {v:?} is not supported by this actool"));
    }
    let end = v.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+' || c == 'e' || c == 'E')).unwrap_or(v.len());
    let unit = &v[end..];
    if !["", "px", "pt"].contains(&unit) {
        return fail(format!("an SVG size in {unit:?} is not supported by this actool"));
    }
    v[..end].parse::<f64>().map_err(|_| format!("the SVG size {v:?} is not supported by this actool"))
}

/// An SVG's size: its width and height, or its view box's.
pub(crate) fn svg_size(data: &[u8]) -> Result<(f64, f64), String> {
    let doc = parse_svg(data)?;
    let root = doc.root_element();
    if root.tag_name().name() != "svg" {
        return fail("not an SVG");
    }
    let view_box = |v: &str| -> Result<(f64, f64), String> {
        let n: Vec<f64> = v.split(|c: char| c == ',' || c.is_whitespace()).filter(|s| !s.is_empty()).map(|s| s.parse::<f64>().map_err(|_| "a view box should be numbers")).collect::<Result<_, _>>()?;
        match n[..] {
            [_, _, w, h] => Ok((w, h)),
            _ => fail("a view box should be four numbers"),
        }
    };
    match (root.attribute("width"), root.attribute("height"), root.attribute("viewBox")) {
        (Some(w), Some(h), vb) => {
            let vb = if w.contains('%') || h.contains('%') { vb.map(view_box).transpose()? } else { None };
            Ok((svg_length(w, vb.map(|v| v.0))?, svg_length(h, vb.map(|v| v.1))?))
        }
        (None, None, Some(vb)) => view_box(vb),
        _ => fail("an SVG without both a width and a height, or a view box, is not supported by this actool"),
    }
}

/// A paint value's colour: None for `none` (and `transparent`, which Xcode
/// takes as none), or a colour.
enum Paint {
    None,
    Color(Color),
    Url(String),
}

fn paint(v: &str) -> Result<Paint, String> {
    let v = v.trim();
    if v == "none" || v == "transparent" {
        return Ok(Paint::None);
    }
    if let Some(rest) = v.strip_prefix("url(") {
        let (target, after) = rest.split_once(')').ok_or("a malformed url()")?;
        if !after.trim().is_empty() {
            return fail("a paint with a fallback is not supported by this actool");
        }
        let id = target.trim().trim_matches(|c| c == '"' || c == '\'').strip_prefix('#').ok_or("a url() to another file is not supported by this actool")?;
        return Ok(Paint::Url(id.to_string()));
    }
    if let Some(rest) = v.strip_prefix("color(") {
        let inner = rest.strip_suffix(')').ok_or("a malformed color()")?;
        let mut parts = inner.split_whitespace();
        if parts.next() != Some("display-p3") {
            return fail(format!("the colour {v:?} is not supported by this actool"));
        }
        let c: Vec<f32> = parts.map(|p| p.parse::<f32>().map_err(|_| format!("the colour {v:?} is not supported by this actool"))).collect::<Result<_, _>>()?;
        if c.len() != 3 {
            return fail(format!("the colour {v:?} is not supported by this actool"));
        }
        return Ok(Paint::Color(Color { space: 3, components: vec![c[0] as f64, c[1] as f64, c[2] as f64, 1.0] }));
    }
    // The parent's colour is drawn, but none counts (three probes).
    if v == "inherit" {
        return Ok(Paint::None);
    }
    if v == "currentColor" || v.starts_with("var(") || v.starts_with("icc-color") {
        return fail(format!("the paint {v:?} is not supported by this actool"));
    }
    let c: svgtypes::Color = v.parse().map_err(|_| format!("the colour {v:?} is not supported by this actool"))?;
    let f = |x: u8| x as f64 / 255.0;
    Ok(Paint::Color(Color { space: 1, components: vec![f(c.red), f(c.green), f(c.blue), f(c.alpha)] }))
}

/// An element's own value of a property: its style attribute's last
/// declaration of it, or else its attribute.
fn own_property<'a>(n: roxmltree::Node<'a, 'a>, name: &str) -> Option<&'a str> {
    let from_style = n.attribute("style").and_then(|s| s.split(';').filter_map(|d| d.split_once(':')).filter(|(k, _)| k.trim() == name).map(|(_, v)| v).last());
    from_style.or_else(|| n.attribute(name))
}

/// What an SVG's style sheets give its elements, by property. Xcode knows
/// them by class and by element, for what comes after the sheet, and an
/// element's own attribute counts over them (24 probes), where the SVG
/// standard has it the other way round: refused where the two would
/// draw differently, or where which rule counts isn't established.
fn styled(doc: &roxmltree::Document) -> Result<std::collections::HashMap<roxmltree::NodeId, Vec<(String, String)>>, String> {
    let mut out: std::collections::HashMap<roxmltree::NodeId, Vec<(String, String)>> = std::collections::HashMap::new();
    for sheet in doc.descendants().filter(|n| n.has_tag_name("style") || n.tag_name().name() == "style") {
        let css: String = sheet.children().filter_map(|c| c.text()).collect();
        if css.contains("/*") || css.contains('@') {
            return fail("an SVG style sheet with comments or @ rules is not supported by this actool");
        }
        for rule in css.split('}').map(str::trim).filter(|r| !r.is_empty()) {
            let (selectors, body) = rule.split_once('{').ok_or("a malformed SVG style sheet")?;
            let properties: Vec<(String, String)> = body.split(';').filter_map(|d| d.split_once(':')).map(|(k, v)| (k.trim().to_string(), v.trim().to_string())).collect();
            for selector in selectors.split(',').map(str::trim) {
                let (class, name) = selector.strip_prefix('.').map_or((false, selector), |c| (true, c));
                if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_') {
                    return fail(format!("the SVG style selector {selector:?} is not supported by this actool"));
                }
                for n in doc.descendants().filter(|n| n.is_element()) {
                    if !(if class { n.attribute("class").is_some_and(|c| c.split_whitespace().any(|c| c == name)) } else { n.tag_name().name() == name }) {
                        continue;
                    }
                    if n.range().start < sheet.range().start {
                        return fail("an SVG style sheet after what it styles is not supported by this actool");
                    }
                    for (k, v) in &properties {
                        let given = out.entry(n.id()).or_default();
                        if own_property(n, k).is_some_and(|own| own.trim() != v) || given.iter().any(|(g, w)| g == k && w != v) {
                            return fail(format!("an SVG element given its {k} twice, one by a style sheet, is not supported by this actool"));
                        }
                        given.push((k.clone(), v.clone()));
                    }
                }
            }
        }
    }
    Ok(out)
}

/// What a `<use>` shows. Xcode puts its attributes on that element, in the
/// place of the element's own, where the SVG standard keeps those (eleven
/// probes): refused where it matters.
fn used<'a>(doc: &'a roxmltree::Document<'a>, n: roxmltree::Node<'a, 'a>) -> Result<roxmltree::Node<'a, 'a>, String> {
    let target = n.attributes().find(|a| a.name() == "href").and_then(|a| a.value().trim().strip_prefix('#')).and_then(|id| doc.descendants().find(|t| t.attribute("id") == Some(id)));
    let Some(target) = target else { return fail("an SVG <use> of nothing in the file is not supported by this actool") };
    for a in n.attributes().filter(|a| !["id", "href"].contains(&a.name())) {
        if target.attribute(a.name()).is_some_and(|v| v != a.value()) {
            return fail(format!("an SVG <use> with a {} of its own beside its element's is not supported by this actool", a.name()));
        }
    }
    Ok(target)
}

/// Whether every colour an SVG paints is light (`LIGHT`). Xcode reads the
/// SVG's elements, not its pixels: an element hidden, transparent or
/// covered counts; one in `defs`, a clip path or a mask doesn't, unless a
/// `<use>` shows it; a gradient's stops count, whatever their opacity; an
/// SVG painting nothing is light (47 probes), as is a shape without a
/// colour shown by a `<use>`, though it is drawn black (one probe).
fn svg_is_light(data: &[u8]) -> Result<bool, String> {
    let doc = parse_svg(data)?;
    const SKIPPED: [&str; 11] = ["defs", "clipPath", "mask", "linearGradient", "radialGradient", "title", "desc", "metadata", "stop", "style", "symbol"];
    // Text makes CoreSVG log an error (one probe): not established.
    const GRAPHICS: [&str; 7] = ["path", "rect", "circle", "ellipse", "line", "polyline", "polygon"];
    const CONTAINERS: [&str; 4] = ["svg", "g", "a", "use"];
    for n in doc.descendants().filter(|n| n.is_element()) {
        let tag = n.tag_name().name();
        if !(SKIPPED.contains(&tag) || GRAPHICS.contains(&tag) || CONTAINERS.contains(&tag)) {
            return fail(format!("the SVG element <{tag}> is not supported by this actool"));
        }
    }
    let styles = styled(&doc)?;
    let property = |n: roxmltree::Node, name: &str| own_property(n, name).map(str::to_string).or_else(|| styles.get(&n.id()).and_then(|s| s.iter().find(|p| p.0 == name)).map(|p| p.1.clone()));
    let mut colors = Vec::new();
    // An element, the paints it inherits and those a `<use>` gives it, and how many of them it is in.
    type Paints = [Option<String>; 2];
    let mut stack: Vec<(roxmltree::Node, Paints, Paints, u32)> = vec![(doc.root_element(), [Some("#000000".to_string()), None], [None, None], 0)];
    while let Some((n, inherited, given, depth)) = stack.pop() {
        let tag = n.tag_name().name();
        if SKIPPED.contains(&tag) && !(tag == "symbol" && depth > 0) {
            continue;
        }
        let own = [0, 1].map(|i| given[i].clone().or_else(|| property(n, ["fill", "stroke"][i])));
        if tag == "use" {
            if depth > 8 {
                return fail("an SVG <use> within itself is not supported by this actool");
            }
            if own[0].is_none() && n.ancestors().skip(1).any(|a| property(a, "fill").is_some()) {
                return fail("an SVG <use> in a coloured group is not supported by this actool");
            }
            stack.push((used(&doc, n)?, [None, None], own, depth + 1));
            continue;
        }
        let paints = [0, 1].map(|i| own[i].clone().or_else(|| inherited[i].clone()));
        if GRAPHICS.contains(&tag) {
            for p in paints.iter().flatten() {
                colors.extend(paint_colors(&doc, p)?);
            }
        }
        for child in n.children().filter(|c| c.is_element()) {
            stack.push((child, paints.clone(), [None, None], depth));
        }
    }
    all_light(&colors)
}

fn paint_colors(doc: &roxmltree::Document, value: &str) -> Result<Vec<Color>, String> {
    match paint(value)? {
        Paint::None => Ok(Vec::new()),
        Paint::Color(c) => Ok(vec![c]),
        Paint::Url(id) => {
            let Some(target) = doc.descendants().find(|n| n.attribute("id") == Some(id.as_str())) else {
                return fail(format!("a paint referring to a missing #{id} is not supported by this actool"));
            };
            if !["linearGradient", "radialGradient"].contains(&target.tag_name().name()) {
                return fail(format!("a paint referring to a <{}> is not supported by this actool", target.tag_name().name()));
            }
            if target.attributes().any(|a| a.name() == "href") {
                return fail("a gradient inheriting another's stops is not supported by this actool");
            }
            let mut out = Vec::new();
            for stop in target.children().filter(|c| c.has_tag_name("stop")) {
                match paint(own_property(stop, "stop-color").unwrap_or("#000000"))? {
                    Paint::Color(c) => out.push(c),
                    Paint::None => {}
                    Paint::Url(_) => return fail("a stop colour of a url() is not supported by this actool"),
                }
            }
            Ok(out)
        }
    }
}

// --- Colours and gradients, as the catalog names them ---------------------------

/// The document's colours and gradients, named in the order they are first
/// used: `Color-1` (white) first, then the background's for light and for
/// dark, then each layer's for light, dark and tinted, front to back. Equal
/// ones share a name; gradients count from 1 with system-light and
/// system-dark, which keep their own names.
struct Paints {
    prefix: String,
    colors: Vec<Color>,
    gradients: Vec<(String, u32, Orientation, Vec<usize>)>,
    next_gradient: usize,
}

/// What a stack or group entry fills with: a colour or a gradient, by
/// index.
#[derive(Clone, Copy, PartialEq, Debug)]
enum PaintRef {
    Color(usize),
    Gradient(usize),
}

impl Paints {
    fn new(name: &str) -> Paints {
        let mut p = Paints { prefix: format!("{name}_Assets/"), colors: Vec::new(), gradients: Vec::new(), next_gradient: 1 };
        p.color(&Color::gray(1.0, 1.0, 6));
        p
    }

    fn color(&mut self, c: &Color) -> usize {
        if let Some(i) = self.colors.iter().position(|x| x == c) {
            return i;
        }
        self.colors.push(c.clone());
        self.colors.len() - 1
    }

    fn fill(&mut self, f: &Fill) -> PaintRef {
        let (kind, orientation, colors, name) = match f {
            Fill::Solid(c) => return PaintRef::Color(self.color(c)),
            Fill::Automatic(c, o) => (0, o.clone(), vec![c.clone()], None),
            Fill::Linear(cs, o) => (1, o.clone(), cs.clone(), None),
            Fill::SystemLight => (1, Orientation::default(), system_light(), Some("system-light")),
            Fill::SystemDark => (1, Orientation::default(), system_dark(), Some("system-dark")),
        };
        let stops: Vec<usize> = colors.iter().map(|c| self.color(c)).collect();
        if let Some(i) = self.gradients.iter().position(|g| g.1 == kind && g.2 == orientation && g.3 == stops) {
            return PaintRef::Gradient(i);
        }
        let name = name.map_or_else(|| format!("Gradient-{}", self.next_gradient), str::to_string);
        self.next_gradient += 1;
        self.gradients.push((name, kind, orientation, stops));
        PaintRef::Gradient(self.gradients.len() - 1)
    }

    fn name(&self, r: PaintRef) -> String {
        match r {
            PaintRef::Color(i) => format!("{}Color-{}", self.prefix, i + 1),
            PaintRef::Gradient(i) => format!("{}{}", self.prefix, self.gradients[i].0),
        }
    }

    fn part(r: PaintRef) -> u16 {
        match r {
            PaintRef::Color(_) => car::PART_COLOR,
            PaintRef::Gradient(_) => PART_GRADIENT,
        }
    }
}

fn le32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

pub(crate) fn tlv(out: &mut Vec<u8>, kind: u32, data: &[u8]) {
    le32(out, kind);
    le32(out, data.len() as u32);
    out.extend_from_slice(data);
}

/// A rendition of a document's (no size, scale or pixel format): `layout`,
/// `name`, its TLVs and its payload.
pub(crate) fn data_csi(name: &str, layout: u16, flags: u32, size: u32, scale: u32, pixel_format: &[u8; 4], tlvs: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut out = b"ISTC".to_vec();
    for v in [1, flags, size, size, scale] {
        le32(&mut out, v);
    }
    out.extend_from_slice(pixel_format);
    le32(&mut out, 0); // colour space
    le32(&mut out, 0); // modification time
    out.extend_from_slice(&layout.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    let mut n = name.as_bytes().to_vec();
    n.truncate(127);
    n.resize(128, 0);
    out.extend_from_slice(&n);
    le32(&mut out, tlvs.len() as u32);
    le32(&mut out, 1);
    le32(&mut out, 0);
    le32(&mut out, payload.len() as u32);
    out.extend_from_slice(tlvs);
    out.extend_from_slice(payload);
    out
}

fn composition(t: &mut Vec<u8>, opacity: f32) {
    let mut c = Vec::new();
    le32(&mut c, 0);
    c.extend_from_slice(&opacity.to_le_bytes());
    tlv(t, 0x3ec, &c);
}

/// A gradient (part 247, layout 1021): `ARGG`, its stop count and kind, 0,
/// its start and stop, then each stop's location and colour by name.
fn gradient_csi(name: &str, kind: u32, o: &Orientation, stops: &[String]) -> Vec<u8> {
    let mut t = Vec::new();
    composition(&mut t, 0.0);
    tlv(&mut t, 0x3ee, &1u32.to_le_bytes());
    let mut p = b"ARGG".to_vec();
    le32(&mut p, stops.len() as u32);
    le32(&mut p, kind);
    for v in [0.0f32, o.0[0], o.0[1], o.0[2], o.0[3]] {
        p.extend_from_slice(&v.to_le_bytes());
    }
    for (i, s) in stops.iter().enumerate() {
        let location = if stops.len() == 1 { 0.0f32 } else { i as f32 / (stops.len() - 1) as f32 };
        p.extend_from_slice(&location.to_le_bytes());
        le32(&mut p, s.len() as u32 + 1);
        p.extend_from_slice(s.as_bytes());
        p.push(0);
    }
    data_csi(name, LAYOUT_GRADIENT, 0, 0, 0, &[0; 4], &t, &p)
}

/// One entry of a stack's or a group's list: where it goes, how it blends
/// and how opaque it is, what it shows (by part and identifier), and its
/// properties.
struct Entry {
    rect: (i32, i32, u32, u32),
    blend: u32,
    opacity: f32,
    part: u16,
    identifier: u16,
    /// Glass for a layer, lighting for a group, 0 for the background.
    flag: u32,
    blur: f32,
    fill: String,
    /// A group's specular, translucency, shadow and the highlight's place.
    effects: [u32; 5],
    /// A group's refraction: strength and depth.
    refractivity: [f32; 2],
}

/// A stack (layout 1019) or a group (layout 1020): its entries, back to
/// front, in four lists (0x3f4, 0x3fc to 0x3fe).
fn layered_csi(name: &str, layout: u16, size: u32, entries: &[Entry]) -> Vec<u8> {
    let n = entries.len() as u32;
    let list = |each: &dyn Fn(&Entry, &mut Vec<u8>)| {
        let mut v = Vec::new();
        le32(&mut v, n);
        le32(&mut v, 0);
        for e in entries {
            each(e, &mut v);
        }
        v
    };
    let mut t = Vec::new();
    tlv(
        &mut t,
        0x3f4,
        &list(&|e, v| {
            le32(v, 0);
            v.extend_from_slice(&e.rect.0.to_le_bytes());
            v.extend_from_slice(&e.rect.1.to_le_bytes());
            le32(v, e.rect.2);
            le32(v, e.rect.3);
            le32(v, e.blend);
            v.extend_from_slice(&e.opacity.to_le_bytes());
            le32(v, 16);
            for (a, x) in [(car::ATTR_ELEMENT, car::ELEMENT_ICON), (car::ATTR_PART, e.part), (car::ATTR_IDENTIFIER, e.identifier)] {
                v.extend_from_slice(&a.to_le_bytes());
                v.extend_from_slice(&x.to_le_bytes());
            }
            le32(v, 0);
        }),
    );
    tlv(
        &mut t,
        0x3fc,
        &list(&|e, v| {
            le32(v, e.flag);
            v.extend_from_slice(&e.blur.to_le_bytes());
            le32(v, e.fill.len() as u32 + 1);
            v.extend_from_slice(e.fill.as_bytes());
            v.push(0);
        }),
    );
    tlv(&mut t, 0x3fd, &list(&|e, v| e.effects.iter().for_each(|x| le32(v, *x))));
    tlv(&mut t, 0x3fe, &list(&|e, v| {
        e.refractivity.iter().for_each(|x| v.extend_from_slice(&x.to_le_bytes()));
        le32(v, 0);
    }));
    composition(&mut t, 1.0);
    if layout == LAYOUT_ICON_STACK {
        let uti = b"public.layeredimage\0";
        let mut u = Vec::new();
        le32(&mut u, uti.len() as u32);
        le32(&mut u, 0);
        u.extend_from_slice(uti);
        tlv(&mut t, 0x3ed, &u);
    }
    tlv(&mut t, 0x3ee, &1u32.to_le_bytes());
    data_csi(name, layout, 0, size, 100, b"ATAD", &t, &[b"DWAR".as_slice(), &[0u8; 8]].concat())
}

/// Where a layer goes on the canvas: its image's size scaled by its and its
/// group's scales (rounded half to even), centred and translated (its
/// group's scale applying to its own translation), the corner rounded
/// down, below zero too. A corner on a whole point may come out one point
/// further, by how the sums are rounded: half the size times the scale is
/// taken off in one rounding, and the group's scale of the translation added
/// in one (every one of 3,840 corners put on whole points, by scales, by
/// translations and in scaled and moved groups). The size is the far corner
/// less the near one, which decides the few that end in a half.
fn rect(width: f64, height: f64, group: Position, layer: Position) -> Result<(i32, i32, u32, u32), String> {
    let s = group.scale * layer.scale;
    if width * s < 0.0 || height * s < 0.0 {
        return fail("a layer of negative size is not supported by this actool");
    }
    let (x, y) = corner(width, height, group, layer);
    let (w, h) = extents(width, height, group, layer);
    Ok((x.floor() as i32, y.floor() as i32, w.round_ties_even() as u32, h.round_ties_even() as u32))
}

/// The corner of `rect` before it is rounded.
fn corner(width: f64, height: f64, group: Position, layer: Position) -> (f64, f64) {
    let of = |size: f64, group_by: f64, by: f64| (-size / 2.0).mul_add(group.scale * layer.scale, group.scale.mul_add(by, CANVAS as f64 / 2.0 + group_by));
    (of(width, group.tx, layer.tx), of(height, group.ty, layer.ty))
}

/// The size of `rect` before it is rounded, its far corner less its near one.
fn extents(width: f64, height: f64, group: Position, layer: Position) -> (f64, f64) {
    let far = |size: f64, near: f64| (size * group.scale).mul_add(layer.scale, near) - near;
    let (x, y) = corner(width, height, group, layer);
    (far(width, x), far(height, y))
}

/// Whether a layer drawn at this size is scaled as much across as down: by its scales' inverses, which can round to the same where the two sizes differ in their last
/// digit, and Xcode's images then show no difference (48 layers of our own at 18 scales, ten of them with sizes that differ and six of those drawn as uneven).
fn evenly((w, h): (f64, f64), (width, height): (f64, f64)) -> bool {
    let (x, y) = (w / width, h / height);
    let one = 1.0 / (x * y);
    y * one == x * one
}

pub struct Layered {
    pub facets: Vec<Facet>,
    pub renditions: Vec<Rendition>,
}

impl Document {
    /// Whether, in dark, light layers take the background's light fill:
    /// when Xcode chooses the background for dark and the light one isn't
    /// dark (Visor's, nearly black, keeps its layers).
    fn swaps_light_layers(&self) -> Result<bool, String> {
        Ok(self.dark_automatic && self.fill.is_light_background()?)
    }

    /// The facets and renditions of the document's layers, as Xcode writes
    /// them for every platform: its images, colours and gradients, and per
    /// appearance its stack and groups.
    pub fn layered(&self) -> Result<Layered, String> {
        let mac = self.platform.mac;
        let mut paints = Paints::new(&self.name);
        let light_fill = paints.fill(&self.fill);
        let dark_fill = paints.fill(&self.dark_fill);
        let swaps = self.swaps_light_layers()?;
        // Each layer's fill per appearance, in order.
        let mut fills: Vec<Vec<[Option<PaintRef>; 3]>> = Vec::new();
        for g in &self.groups {
            let mut group = Vec::new();
            for l in &g.layers {
                let image = self.images.iter().find(|i| i.file == l.image).unwrap();
                let mut refs = [None; 3];
                for (k, a) in Appearance::ALL.iter().enumerate() {
                    // Hidden in this appearance, a layer keeps its fill.
                    let look = &l.looks[k];
                    refs[k] = match (*a, &look.fill) {
                        // In dark, a light layer takes the background's
                        // light fill, while Xcode chooses the
                        // background's.
                        (Appearance::Dark, f) if swaps && look.takes_icons_fill(&g.looks[k]) => {
                            // A PNG layer without a fill keeps its own (one
                            // of the holdout's documents); with one, it goes
                            // by the fill, as an SVG's does (another).
                            let light = match f {
                                None if !image.svg => false,
                                None => image.light,
                                Some(f) => f.is_light()?,
                            };
                            if light {
                                Some(self.light_fill_with_alpha(f.as_ref())?.map_or(light_fill, |f| paints.fill(&f)))
                            } else {
                                f.as_ref().map(|f| paints.fill(f))
                            }
                        }
                        (_, f) => f.as_ref().map(|f| paints.fill(f)),
                    };
                }
                group.push(refs);
            }
            fills.push(group);
        }

        let mut facets = Vec::new();
        let mut renditions = Vec::new();
        let facet = |name: &str, part: u16| Facet { name: name.to_string(), attrs: vec![(car::ATTR_ELEMENT, car::ELEMENT_ICON), (car::ATTR_PART, part), (car::ATTR_IDENTIFIER, name_identifier(name))] };
        let attrs = |appearance: Option<u16>, id: u16, part: u16| {
            let mut a = Vec::new();
            if let Some(v) = appearance {
                a.push((car::ATTR_APPEARANCE, v));
            }
            a.extend([(car::ATTR_SCALE, 1), (car::ATTR_IDENTIFIER, id), (car::ATTR_ELEMENT, car::ELEMENT_ICON), (car::ATTR_PART, part)]);
            a
        };

        for image in &self.images {
            facets.push(facet(&image.facet, car::PART_IMAGE));
            let id = name_identifier(&image.facet);
            let csi = if image.svg {
                let mut csi = crate::vector::csi("image.svg", crate::vector::Kind::Svg, &image.data, 0).0;
                if self.svg_p3 {
                    csi[28..32].copy_from_slice(&3u32.to_le_bytes());
                }
                csi
            } else {
                // As a tvOS stack's layers: opaque when its PNG has no
                // alpha. Grey ones as GA8, opaque when every pixel is, as
                // image sets' (two probes).
                let img = crate::image::decode_png(&image.data)?;
                let (crate::image::Bgra { width: w, height: h, data: bgra }, gray) = (crate::thumbnail::stored(&image.data, &img, CANVAS as usize), img.is_gray());
                let (size, file) = ((w as u32, h as u32), (img.width as u32, img.height as u32));
                if gray {
                    let opaque = bgra.chunks_exact(4).all(|p| p[3] == 255);
                    let ga: Vec<u8> = bgra.chunks_exact(4).flat_map(|p| [p[0], p[3]]).collect();
                    let payload = dmp2::encode_gray(w, h, &ga, opaque).map_err(|e| format!("{}: {e}", image.file))?;
                    car::dmp2_layer_csi("image.png", size, file, car::Pixels::Gray, opaque, &payload)
                } else {
                    let opaque = !crate::image::png_has_alpha(&image.data);
                    let payload = dmp2::encode(w, h, &bgra, opaque).map_err(|e| format!("{}: {e}", image.file))?;
                    car::dmp2_layer_csi("image.png", size, file, car::Pixels::Bgra, true, &payload)
                }
            };
            renditions.push(Rendition { attrs: attrs(None, id, car::PART_IMAGE), csi });
        }
        for (i, c) in paints.colors.iter().enumerate() {
            let name = paints.name(PaintRef::Color(i));
            facets.push(facet(&name, car::PART_COLOR));
            let components = c.stored();
            renditions.push(Rendition { attrs: attrs(None, name_identifier(&name), car::PART_COLOR), csi: car::color_csi(&name, c.space, &components) });
        }
        for (i, (_, kind, o, stops)) in paints.gradients.iter().enumerate() {
            let name = paints.name(PaintRef::Gradient(i));
            facets.push(facet(&name, PART_GRADIENT));
            let stops: Vec<String> = stops.iter().map(|&s| paints.name(PaintRef::Color(s))).collect();
            renditions.push(Rendition { attrs: attrs(None, name_identifier(&name), PART_GRADIENT), csi: gradient_csi(&name, *kind, o, &stops) });
        }

        let stack_id = name_identifier(&self.name);
        for g in &self.groups {
            facets.push(facet(&format!("{}/{}", self.name, g.name), PART_ICON_GROUP));
        }
        for (k, a) in Appearance::ALL.iter().enumerate() {
            let value = a.value(mac);
            let background = if *a == Appearance::Dark { dark_fill } else { light_fill };
            let mut stack = vec![Entry {
                rect: (0, 0, 0, 0),
                blend: 0,
                opacity: 1.0,
                part: Paints::part(background),
                identifier: name_identifier(&paints.name(background)),
                flag: 0,
                blur: 0.0,
                fill: String::new(),
                effects: [0; 5],
                refractivity: [0.0; 2],
            }];
            for (gi, g) in self.groups.iter().enumerate().rev() {
                let look = &g.looks[k];
                let group_name = format!("{}/{}", self.name, g.name);
                let group_id = name_identifier(&group_name);
                stack.push(Entry {
                    rect: (0, 0, 0, 0),
                    blend: look.blend,
                    opacity: if look.hidden { 0.0 } else { look.opacity },
                    part: PART_ICON_GROUP,
                    identifier: group_id,
                    flag: look.lighting,
                    blur: look.blur,
                    fill: String::new(),
                    effects: [look.specular as u32, look.translucency.to_bits(), look.shadow_kind, look.shadow_opacity.to_bits(), look.specular_place],
                    refractivity: look.refractivity,
                });
                let mut layers = Vec::new();
                for (li, l) in g.layers.iter().enumerate().rev() {
                    let ll = &l.looks[k];
                    let image = self.images.iter().find(|i| i.file == l.image).unwrap();
                    layers.push(Entry {
                        rect: rect(image.width, image.height, look.position, ll.position)?,
                        blend: ll.blend,
                        // Hidden in this appearance only: kept, invisible
                        // and without glass (two probes).
                        opacity: if ll.hidden { 0.0 } else { ll.opacity },
                        part: car::PART_IMAGE,
                        identifier: name_identifier(&image.facet),
                        flag: (ll.glass && !ll.hidden && !look.hidden) as u32,
                        blur: 0.0,
                        fill: fills[gi][li][k].map(|r| paints.name(r)).unwrap_or_default(),
                        effects: [0; 5],
                refractivity: [0.0; 2],
                    });
                }
                renditions.push(Rendition { attrs: attrs(Some(value), group_id, PART_ICON_GROUP), csi: layered_csi("IconGroup", LAYOUT_ICON_GROUP, 0, &layers) });
            }
            renditions.push(Rendition { attrs: attrs(Some(value), stack_id, PART_ICON_STACK), csi: layered_csi(&format!("{}.iconstack", self.name), LAYOUT_ICON_STACK, CANVAS, &stack) });
        }
        Ok(Layered { facets, renditions })
    }

    /// The background's light fill for a light layer in dark: as it is for a
    /// layer without a fill of its own or with a system one, otherwise with
    /// its colours' alpha the layer's fill's first colour's, itself when that
    /// changes nothing (eight probes and six of the holdouts' documents). None for the background's fill as it is.
    fn light_fill_with_alpha(&self, layer: Option<&Fill>) -> Result<Option<Fill>, String> {
        // Without a fill, or with a system one, as it is (one of the
        // holdout's documents each).
        let Some(layer) = layer.filter(|f| !matches!(f, Fill::SystemLight | Fill::SystemDark)) else {
            return Ok(None);
        };
        // The alpha of the fill's first colour, whatever the others' (six
        // probes and three of the second holdout's documents).
        let alpha = layer.stops().first().map_or(1.0, Color::alpha);
        if alpha == 1.0 && matches!(self.fill, Fill::SystemLight | Fill::SystemDark) {
            return Ok(None);
        }
        Ok(Some(match &self.fill {
            Fill::Solid(c) => Fill::Solid(c.with_alpha(alpha)),
            Fill::Automatic(c, o) => Fill::Automatic(c.with_alpha(alpha), o.clone()),
            Fill::Linear(cs, o) => Fill::Linear(cs.iter().map(|c| c.with_alpha(alpha)).collect(), o.clone()),
            // Translucent, system-light becomes a gradient of its own, from
            // white to 0.961 (not its 0.925) grey, whatever the alpha or the
            // fill's colour space (ten probes).
            Fill::SystemLight => Fill::Linear(vec![Color::gray(1.0, alpha, 2), Color::gray(0.961, alpha, 2)], Orientation::default()),
            Fill::SystemDark => return fail("a translucent light layer on a system-dark background is not supported by this actool"),
        }))
    }
}

// --- Rasters ---------------------------------------------------------------------------

fn paint_shader(f: &Fill, alpha: f32) -> tiny_skia::Shader<'static> {
    let c = |c: &Color| {
        let [r, g, b, a] = c.srgb8();
        tiny_skia::Color::from_rgba(r, g, b, a * alpha).unwrap()
    };
    let (stops, o) = match f {
        Fill::Solid(x) => return tiny_skia::Shader::SolidColor(c(x)),
        // Lighter at the start, the colour at the stop.
        Fill::Automatic(x, o) => {
            let [r, g, b, a] = x.srgb8();
            let lighter = tiny_skia::Color::from_rgba(r + (1.0 - r) * 0.25, g + (1.0 - g) * 0.25, b + (1.0 - b) * 0.25, a * alpha).unwrap();
            (vec![lighter, c(x)], o.clone())
        }
        Fill::Linear(xs, o) => (xs.iter().map(c).collect(), o.clone()),
        Fill::SystemLight => (system_light().iter().map(c).collect(), Orientation::default()),
        Fill::SystemDark => (system_dark().iter().map(c).collect(), Orientation::default()),
    };
    let n = CANVAS as f32;
    let first = stops[0];
    let stops: Vec<tiny_skia::GradientStop> = stops.iter().enumerate().map(|(i, s)| tiny_skia::GradientStop::new(i as f32 / (stops.len() - 1).max(1) as f32, *s)).collect();
    let (start, end) = (tiny_skia::Point::from_xy(o.0[0] * n, o.0[1] * n), tiny_skia::Point::from_xy(o.0[2] * n, o.0[3] * n));
    tiny_skia::LinearGradient::new(start, end, stops, tiny_skia::SpreadMode::Pad, tiny_skia::Transform::identity()).unwrap_or(tiny_skia::Shader::SolidColor(first))
}

/// An image drawn at its place, alone on a canvas.
fn draw_image(image: &Image, r: (i32, i32, u32, u32)) -> Result<tiny_skia::Pixmap, String> {
    let mut layer = tiny_skia::Pixmap::new(CANVAS, CANVAS).unwrap();
    let (sx, sy) = (r.2 as f32 / image.width.max(1.0) as f32, r.3 as f32 / image.height.max(1.0) as f32);
    let placement = tiny_skia::Transform::from_row(sx, 0.0, 0.0, sy, r.0 as f32, r.1 as f32);
    if image.svg {
        let tree = usvg::Tree::from_data(&crate::pathraster::in_srgb(&image.data).map_err(|e| format!("{}: {e}", image.file))?, &usvg::Options::default()).map_err(|e| format!("{}: {e}", image.file))?;
        let fit = tiny_skia::Transform::from_scale(image.width as f32 / tree.size().width(), image.height as f32 / tree.size().height());
        resvg::render(&tree, placement.pre_concat(fit), &mut layer.as_mut());
    } else {
        let img = crate::image::decode_png(&image.data)?;
        let size = tiny_skia::IntSize::from_wh(img.width as u32, img.height as u32).ok_or("empty image")?;
        let mut premultiplied = Vec::with_capacity(img.data.len());
        for p in img.data.chunks_exact(4) {
            let a = p[3] as u32;
            let m = |c: u8| ((c as u32 * a + 127) / 255) as u8;
            premultiplied.extend_from_slice(&[m(p[0]), m(p[1]), m(p[2]), p[3]]);
        }
        let pix = tiny_skia::Pixmap::from_vec(premultiplied, size).ok_or("bad image")?;
        layer.draw_pixmap(0, 0, pix.as_ref(), &tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bicubic, ..Default::default() }, placement, None);
    }
    Ok(layer)
}

/// The alpha channel blurred by three passes of a box blur in each
/// direction (close to a Gaussian).
fn blurred_alpha(src: &[u8], w: usize, h: usize, radius: usize) -> Vec<f32> {
    let mut a: Vec<f32> = src.chunks_exact(4).map(|p| p[3] as f32 / 255.0).collect();
    let mut tmp = vec![0f32; a.len()];
    let width = (2 * radius + 1) as f32;
    for (lines, len, step, stride) in [(h, w, 1, w), (w, h, w, 1)].repeat(3) {
        for l in 0..lines {
            let base = l * stride;
            let at = |a: &[f32], i: isize| if i < 0 || i as usize >= len { 0.0 } else { a[base + i as usize * step] };
            let r = radius as isize;
            let mut acc: f32 = (-r..=r).map(|i| at(&a, i)).sum();
            for i in 0..len as isize {
                tmp[base + i as usize * step] = acc / width;
                acc += at(&a, i + r + 1) - at(&a, i - r);
            }
        }
        std::mem::swap(&mut a, &mut tmp);
    }
    a
}

impl Document {
    /// This actool's own rendering of an appearance, 1024 px square and
    /// opaque: the background, then each group's layers back to front
    /// (filled where the document fills them) over a blurred shadow, with
    /// no glass, specular highlights or translucency. Tinted is the dark
    /// rendering's layers, in grey, on black.
    pub fn render(&self, appearance: Appearance) -> Result<Rgba, String> {
        let k = Appearance::ALL.iter().position(|a| *a == appearance).unwrap();
        let swaps = self.swaps_light_layers()?;
        let mut canvas = tiny_skia::Pixmap::new(CANVAS, CANVAS).unwrap();
        let black = Fill::Solid(Color::gray(0.0, 1.0, 6));
        let background = match appearance {
            Appearance::Light => &self.fill,
            Appearance::Dark => &self.dark_fill,
            Appearance::Tinted => &black,
        };
        let full = tiny_skia::Rect::from_xywh(0.0, 0.0, CANVAS as f32, CANVAS as f32).unwrap();
        canvas.fill_rect(full, &tiny_skia::Paint { shader: paint_shader(background, 1.0), ..Default::default() }, tiny_skia::Transform::identity(), None);
        for g in self.groups.iter().rev() {
            let look = &g.looks[k];
            if look.hidden {
                continue;
            }
            let mut content = tiny_skia::Pixmap::new(CANVAS, CANVAS).unwrap();
            for l in g.layers.iter().rev() {
                let ll = &l.looks[k];
                if ll.hidden {
                    continue;
                }
                let image = self.images.iter().find(|i| i.file == l.image).unwrap();
                let mut layer = draw_image(image, rect(image.width, image.height, look.position, ll.position)?)?;
                let fill = match (appearance, &ll.fill) {
                    (Appearance::Dark, None) if image.svg && image.light && swaps && ll.takes_icons_fill(look) => Some(&self.fill),
                    (_, f) => f.as_ref(),
                };
                if let Some(f) = fill {
                    let mut painted = tiny_skia::Pixmap::new(CANVAS, CANVAS).unwrap();
                    painted.fill_rect(full, &tiny_skia::Paint { shader: paint_shader(f, 1.0), ..Default::default() }, tiny_skia::Transform::identity(), None);
                    let mask = tiny_skia::Mask::from_pixmap(layer.as_ref(), tiny_skia::MaskType::Alpha);
                    layer.fill(tiny_skia::Color::TRANSPARENT);
                    layer.draw_pixmap(0, 0, painted.as_ref(), &tiny_skia::PixmapPaint::default(), tiny_skia::Transform::identity(), Some(&mask));
                }
                content.draw_pixmap(0, 0, layer.as_ref(), &tiny_skia::PixmapPaint { opacity: ll.opacity.clamp(0.0, 1.0), ..Default::default() }, tiny_skia::Transform::identity(), None);
            }
            if look.shadow_kind != 0 && look.shadow_opacity > 0.0 {
                let (w, h) = (CANVAS as usize, CANVAS as usize);
                let a = blurred_alpha(content.data(), w, h, 12);
                let offset = 10usize;
                let opacity = look.shadow_opacity.clamp(0.0, 1.0);
                let data = canvas.data_mut();
                for y in offset..h {
                    for x in 0..w {
                        let s = a[(y - offset) * w + x] * opacity;
                        for c in &mut data[(y * w + x) * 4..][..3] {
                            *c = (*c as f32 * (1.0 - s)).round() as u8;
                        }
                    }
                }
            }
            canvas.draw_pixmap(0, 0, content.as_ref(), &tiny_skia::PixmapPaint { opacity: look.opacity.clamp(0.0, 1.0), ..Default::default() }, tiny_skia::Transform::identity(), None);
        }
        // The canvas is opaque, so its premultiplied pixels are straight ones.
        let mut data = canvas.take();
        for p in data.chunks_exact_mut(4) {
            if appearance == Appearance::Tinted {
                let y = (0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32).round() as u8;
                p[..3].fill(y);
            }
            p[3] = 255;
        }
        Ok(Rgba { width: CANVAS as usize, height: CANVAS as usize, data })
    }

    /// One group's inputs of the glass composite; None where the model doesn't cover the group.
    fn glass_group(&self, g: &Group, appearance: Appearance, margin: bool, out: usize, canvas: usize) -> Result<Option<GlassGroup>, String> {
        let k = Appearance::ALL.iter().position(|a| *a == appearance).unwrap();
        let look = &g.looks[k];
        let swaps = self.swaps_light_layers()?;
        let (mut layers, mut tiles, mut shapes, mut outlines) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut scaled = false;
        // the box of each layer's image on the sheet those of several shapes with a fill of their own share
        let mut taken = Vec::new();
        // whether each layer is without glass, drawn as an image
        let mut unlit = Vec::new();
        let mut filled = Vec::new();
        // drawn as Icon Composer stacks them: the last listed first
        for l in g.layers.iter().rev().filter(|l| !l.looks[k].hidden) {
            let ll = &l.looks[k];
            let image = self.images.iter().find(|i| i.file == l.image).unwrap();
            let r = rect(image.width, image.height, look.position, ll.position)?;
            scaled |= look.position.scale * ll.position.scale != 1.0;
            let (tw, th) = if image.svg {
                let tree = usvg::Tree::from_data(&image.data, &usvg::Options::default()).map_err(|e| format!("{}: {e}", image.file))?;
                (tree.size().width() as f64, tree.size().height() as f64)
            } else {
                (image.width, image.height)
            };
            // a PNG as it is drawn, from the file and not from the smaller one stored of a large one, and itself: one with more pixels than it has in the image drawn, whatever its layer's scale, is first resampled to those
            let pixels = if image.svg {
                None
            } else {
                let whole = crate::image::decode_png(&image.data)?.to_bgra();
                let [w, h] = [image.width, image.height].map(|v| ((v * out as f64 / 1024.0).round() as usize).max(1));
                let drawn = if w < whole.width || h < whole.height { crate::image::resize(&whole, w, h) } else { whole.clone() };
                Some((drawn, whole))
            };
            let scale = look.position.scale * ll.position.scale;
            // on the iPhone the shadow of one that is alone without glass, as large as it is, is resampled to its smaller size in one go, but in
            // Tintable, which makes it 1,021 of 1,024 pixels about its middle (two pictures of our own; the reason isn't known)
            let once = canvas == CANVAS as usize && !ll.glass && scale == 1.0 && appearance != Appearance::Tinted && g.layers.iter().filter(|l| !l.looks[k].hidden).count() == 1;
            let picture = |at: &dyn Fn(f64, f64) -> (f64, f64), ink: crate::pathraster::Ink, shadow: bool| {
                pixels.as_ref().map(|(drawn, whole)| {
                    let corner = at(0.0, 0.0);
                    let of = |img: &crate::image::Bgra| {
                        let texels = img.data.chunks_exact(4).map(|t| [t[2], t[1], t[0], t[3]].map(f32::from)).collect();
                        crate::pathraster::Picture { width: img.width, height: img.height, texels, corner, by: (at(1.0, 0.0).0 - corner.0) * whole.width as f64 / img.width as f64, cubic: scale != 1.0 || canvas != 1024 }
                    };
                    let mut p = of(drawn);
                    if shadow {
                        p = p.halved();
                        if once && p.width < drawn.width {
                            p = crate::pathraster::Picture { cubic: false, ..of(&crate::image::resize(whole, p.width, p.height)) };
                        }
                    }
                    crate::pathraster::Polygon::of_picture(std::sync::Arc::new(p), ink)
                })
            };
            // at the scale itself from the corner rounded down, not at the size rounded (scales of 0.8, 0.93 and 1.05 of a 1,024-pt image)
            let by = look.position.scale * ll.position.scale;
            let unit = canvas as f64 / CANVAS as f64;
            let at = |x: f64, y: f64| ((r.0 as f64 + x * by * image.width / tw) * unit, (r.1 as f64 + y * by * image.height / th) * unit);
            // a layer's own fill, or in dark for a light layer the icon's (`layered`), colours its shapes, opaque, an automatic
            // gradient eased over the layer's own rows; tintable draws the greys of a fill and of gradients' stops, and
            // `greys` makes the rest of the raster grey
            let swapped = appearance == Appearance::Dark && swaps && ll.takes_icons_fill(look);
            let light = swapped && ll.fill.as_ref().map_or(Ok(image.light), Fill::is_light)?;
            let borrowed = if light { self.light_fill_with_alpha(ll.fill.as_ref())? } else { None };
            let own_fill = if light { Some(borrowed.as_ref().unwrap_or(&self.fill)) } else { ll.fill.as_ref() };
            // a layer without a fill of its own leaves shapes without paint out of its colours, but not of its light
            let all_filled = if image.svg { crate::pathraster::all_filled(&image.data) } else { Vec::new() };
            let svg = if own_fill.is_some() { &all_filled } else { &image.data };
            // a layer is cut at its own canvas and lit along the cut, where that ends inside the icon's
            let within_canvas = |shapes: Vec<crate::pathraster::Polygon>, shadow: bool| {
                let (from, to, icon) = (at(0.0, 0.0), at(tw, th), canvas as f64);
                let (mut a, mut b) = if shadow { (crate::derived::shadow_point(from, canvas), crate::derived::shadow_point(to, canvas)) } else { (from, to) };
                (a.0, a.1) = (if from.0 > 0.0 { a.0 } else { -FAR }, if from.1 > 0.0 { a.1 } else { -FAR });
                (b.0, b.1) = (if to.0 < icon { b.0 } else { FAR }, if to.1 < icon { b.1 } else { FAR });
                crate::pathraster::cut_to(shapes, (a.0, a.1, b.0, b.1))
            };
            // the layer's polygons laid out by a map from the SVG's units
            let polygons = |at: &dyn Fn(f64, f64) -> (f64, f64), ink: Ink, bounded: bool, shadow: bool| -> Option<Vec<crate::pathraster::Polygon>> {
                let shapes = match picture(at, match ink {
                    _ if own_fill.is_some() => crate::pathraster::Ink::Fill,
                    Ink::P3 => crate::pathraster::Ink::P3,
                    Ink::Grey => crate::pathraster::Ink::Grey,
                    Ink::Srgb => crate::pathraster::Ink::Own,
                }, shadow) {
                    Some(p) => vec![p],
                    None => (if own_fill.is_some() && !shadow { crate::pathraster::svg_in_a_fill } else { crate::pathraster::svg_polygons })(svg, at).ok()?,
                };
                let mut layer = within_canvas(shapes, shadow);
                if let Some(fill) = own_fill.map(|f| f.glass_stops(ink)) {
                    let (top, gradient, alphas) = fill;
                    let bounds = crate::pathraster::pixels(crate::pathraster::extent(layer.iter())?);
                    for p in &mut layer {
                        p.colour = top;
                        p.wide = None;
                        p.opacity = if gradient.is_some() { 1.0 } else { alphas[0] };
                        p.within = bounded.then(|| crate::pathraster::Primitive::upright(bounds));
                        p.gradient = gradient.map(|(bottom, ramp, way)| crate::pathraster::Linear { alphas: alphas.to_vec(), ..crate::pathraster::eased(bounds, way, top, bottom, ramp) });
                    }
                } else {
                    layer.iter_mut().for_each(|p| match ink {
                        Ink::Srgb => {}
                        Ink::Grey => p.make_grey(),
                        Ink::P3 => p.make_p3(),
                    });
                }
                Some(layer)
            };
            let Some(mut layer) = polygons(&at, if appearance == Appearance::Tinted { Ink::Grey } else { Ink::Srgb }, false, false) else { return Ok(None) };
            // a layer with a fill of its own is drawn through the rectangle of its bounds too, unless it is nothing but a rectangle, or one
            // with round corners whose sides are what single precision has them as (18 of 18; of the 22 others 16 are drawn through it)
            // or, unscaled on the iPhone, that stays within it (`outgrows`, decided below when the whole group is known)
            let plain = !image.svg || matches!(&layer[..], [p] if p.filled_pixels().is_some());
            let alone = plain || matches!(&layer[..], [p] if p.is_rounded_rectangle() && p.is_single());
            if !alone && own_fill.is_some() {
                // a shape that lies wholly off the icon is no part of it
                let on = |p: &&crate::pathraster::Polygon| p.shows(canvas as f64);
                let Some(bounds) = crate::pathraster::extent(layer.iter().filter(on)).map(crate::pathraster::pixels) else { return Ok(None) };
                layer.iter_mut().for_each(|p| p.within = Some(crate::pathraster::Primitive::upright(bounds)));
            }
            let Some(mut tile) = polygons(&|x, y| crate::derived::shadow_point(at(x, y), canvas), Ink::P3, !plain, true) else { return Ok(None) };
            // what lies off the canvas casts no shadow
            if let Some(b) = crate::pathraster::extent(tile.iter()) {
                let ((x0, y0), (x1, y1)) = (crate::derived::shadow_point((0.0, 0.0), canvas), crate::derived::shadow_point((canvas as f64, canvas as f64), canvas));
                if b.0 < x0 || b.1 < y0 || b.2 > x1 || b.3 > y1 {
                    // the canvas's sides alone cut it: one that lies on another would be taken twice
                    let (own, alone) = (crate::pathraster::pixels(b), tile.iter().all(|p| p.within.is_none()));
                    let side = |v: f64, edge: f64, cut: bool, out: f64| if cut { edge } else if alone { out } else { v };
                    let on = (side(own.0, x0, b.0 < x0, -FAR), side(own.1, y0, b.1 < y0, -FAR), side(own.2, x1, b.2 > x1, FAR), side(own.3, y1, b.3 > y1, FAR));
                    tile.iter_mut().for_each(|p| p.within = Some(crate::pathraster::Primitive::upright(on)));
                }
            }
            let size = extents(image.width, image.height, look.position, ll.position);
            taken.push(Some(&layer).filter(|l| own_fill.is_some() && l.len() > 1).and_then(|l| crate::pathraster::taken(l, canvas as f64)));
            crate::pathraster::thin_strokes(&mut layer, evenly(size, (image.width, image.height)), size.0 / image.width == size.1 / image.height);
            // a lone shape's paint takes the layer's opacity, and so does a fill of its own, which is painted once; the shapes of
            // another are drawn over one another first (`Polygon::veil`)
            let opacity = ll.opacity as f64;
            if own_fill.is_some() || layer.len() == 1 {
                layer.iter_mut().for_each(|p| p.opacity *= opacity);
            } else if opacity != 1.0 || ll.blend != 0 {
                layer.iter_mut().for_each(|p| p.veil = Some((layers.len(), opacity)));
            }
            layer.iter_mut().for_each(|p| p.blend = ll.blend);
            layers.push(layer);
            tiles.push((tile, opacity, ll.blend));
            unlit.push(!ll.glass);
            filled.push(own_fill.is_some());
            shapes.push(within_canvas(match picture(&at, crate::pathraster::Ink::Own, false) { Some(p) => vec![p], None => crate::pathraster::svg_shapes(&all_filled, &at)? }, false));
            // the layer's outlines as drawn, shapes without paint among them: bounds are taken from these, as the field's shapes differ
            // from them in the last digit, which moves a side on a whole pixel by one
            outlines.push(match picture(&at, crate::pathraster::Ink::Own, false).map_or_else(|| crate::pathraster::svg_polygons(&all_filled, &at), |p| Ok(vec![p])) {
                Ok(all) => within_canvas(all, false),
                Err(_) => return Ok(None),
            });
        }
        // a rounded rectangle alone in a layer with a fill of its own that reaches past its bounds is drawn through them
        if let Some(b) = crate::pathraster::extent(layers.iter().flatten()).filter(|_| canvas == CANVAS as usize) {
            let from = b.0.max(0.0).floor();
            for (layer, _) in layers.iter_mut().zip(&filled).filter(|(_, filled)| **filled) {
                if let [p] = &mut layer[..] {
                    if p.outgrows(from) == Some(true) {
                        p.within = Some(crate::pathraster::Primitive::upright(crate::pathraster::pixels(p.extent())));
                    }
                }
            }
        }
        // they are given their places in the order they are listed
        let sharing: Vec<_> = (0..layers.len()).rev().filter_map(|i| Some((i, taken[i]?))).collect();
        let places = crate::sheet::places(&sharing.iter().map(|(_, b)| (b.2 - b.0, b.3 - b.1)).collect::<Vec<_>>());
        for ((i, b), place) in sharing.iter().zip(places) {
            // one too large for the sheet starts where an image of its own does
            let (sheet, x, y) = place.unwrap_or((usize::MAX - i, 0, 0));
            layers[*i].iter_mut().for_each(|p| p.place = Some((sheet, x - b.0, y - b.1)));
        }
        // a layer of opacity 0 is no part of the image, but of the glass
        let mut polys: Vec<_> = layers.iter().flatten().filter(|p| p.opacity > 0.0 && p.veil.is_none_or(|v| v.1 > 0.0)).cloned().collect();
        if polys.is_empty() {
            polys = layers.concat();
        }
        // layers without glass beside others with it are no part of the glass: not of its shape, its light nor its rows
        let flat = unlit.iter().all(|p| *p);
        let glass: Vec<_> = (0..layers.len()).filter(|i| flat || !unlit[*i]).collect();
        let (mut shapes, outlines): (Vec<_>, Vec<_>) = glass.iter().map(|i| (std::mem::take(&mut shapes[*i]), std::mem::take(&mut outlines[*i]))).unzip();
        // a rectangle on whole pixels fills them to its corners in the field's mask, where others have the ramp's
        for shape in shapes.iter_mut().filter(|s| s.len() > 1) {
            shape.iter_mut().filter(|p| p.on_pixels()).for_each(|p| p.primitive = None);
        }
        // a rectangle fills the pixels it touches in the field's mask when it is alone in its group, or in the lowest layer of one lit
        // layer by layer
        if shapes.len() == 1 || look.lighting == 2 {
            if let (Some([shape]), Some([drawn])) = (shapes.first_mut().map(|l| &mut l[..]), glass.first().map(|i| &layers[*i][..])) {
                shape.primitive = drawn.filled_pixels().or(shape.primitive.take());
            }
        }
        // in a group lit as one shape each layer is drawn through the rectangle of its bounds: a side that lies there is taken twice,
        // unless the group ends there too
        if shapes.len() > 1 && look.lighting != 2 {
            let bounds = |polys: &[crate::pathraster::Polygon]| crate::pathraster::extent(polys.iter()).map(crate::pathraster::pixels);
            // a shape without paint counts too
            let Some(all) = bounds(&outlines.concat()) else { return Ok(None) };
            for (shape, outline) in shapes.iter_mut().zip(&outlines) {
                let Some(own) = bounds(outline) else { continue };
                let beyond = canvas as f64;
                // ends there but for the last digit of single precision
                let (wide, high) = ((own.2 - own.0) * f32::EPSILON as f64, (own.3 - own.1) * f32::EPSILON as f64);
                let through = (
                    if own.0 - all.0 > wide { own.0 } else { -beyond },
                    if own.1 - all.1 > high { own.1 } else { -beyond },
                    if all.2 - own.2 > wide { own.2 } else { 2.0 * beyond },
                    if all.3 - own.3 > high { own.3 } else { 2.0 * beyond },
                );
                shape.iter_mut().for_each(|p| p.within = Some(crate::pathraster::Primitive::upright(through)));
            }
        }
        // the layer rect Xcode draws the group's raster in: the union's bounds on whole pixels (Visor's 204,204,616,624).
        // A scaled layer gets one pixel more on each axis, placed about a centre half a pixel up and left (the 600-px disc
        // at 0.6, 0.8 and 1.2: rasters of 361, 481 and 721 px at 331..692 x 451..812, 271..752, 151..872; the body draw's
        // uniforms carry 512/361 and the centre 511.5); measured with content edges on whole pixels only.
        let rect = |polys: &[crate::pathraster::Polygon]| -> Option<(i32, i32, i32, i32)> {
            // what lies off the canvas is no part of it
            let (b, side) = (crate::pathraster::extent(polys.iter())?, |v: f64| v.clamp(0.0, canvas as f64));
            let (x0, y0, x1, y1) = crate::pathraster::pixels((side(b.0), side(b.1), side(b.2), side(b.3)));
            Some(if scaled {
                let (w, h) = ((x1.ceil() - x0.floor()) as i32 + 1, (y1.ceil() - y0.floor()) as i32 + 1);
                let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
                let (ox, oy) = ((cx - w as f64 / 2.0).floor() as i32, (cy - h as f64 / 2.0).floor() as i32);
                (ox, oy, ox + w, oy + h)
            } else {
                (x0.floor() as i32, y0.floor() as i32, x1.ceil() as i32, y1.ceil() as i32)
            })
        };
        let Some((left, top, right, bottom)) = crate::pathraster::extent(polys.iter()) else { return Ok(None) };
        // nothing of it on the canvas
        if left >= canvas as f64 || top >= canvas as f64 || right <= 0.0 || bottom <= 0.0 {
            return Ok(None);
        }
        // the body's rows are those of the glass on the canvas
        let Some((_, top, _, bottom)) = crate::pathraster::extent(glass.iter().flat_map(|i| &layers[*i])) else { return Ok(None) };
        let (top, bottom) = (top.max(0.0), bottom.min(canvas as f64));
        let unit = CANVAS as f64 / canvas as f64;
        let rows = (top * unit, (bottom - top) * unit);
        let Some((x0, y0, x1, y1)) = rect(&polys) else { return Ok(None) };
        // a scaled raster's dither starts a texel earlier on each axis (Printer in Dark: 90.6% exact against 68.5%), and off the
        // canvas where its extra pixel lies there
        let dither = if scaled { ((31 - x0.min(0)) as usize, (31 - y0.min(0)) as usize) } else { (0, 0) };
        let (x0, y0, x1, y1) = (x0.max(0), y0.max(0), x1.min(canvas as i32), y1.min(canvas as i32));
        // a layer's own field's corner, of its shapes without paint too; a layer without shapes has no field either
        let corners: Vec<_> = outlines.iter().map(|l| match &l[..] {
            // a picture's is its own, scaled or not
            [crate::pathraster::Polygon { picture: Some((p, _)), .. }] => (p.corner.0.max(0.0) as usize, p.corner.1.max(0.0) as usize),
            _ => rect(l).map_or((0, 0), |r| (r.0.max(0) as usize, r.1.max(0) as usize)),
        }).collect();
        let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
        let size = canvas;
        let draw = if appearance == Appearance::Tinted { crate::pathraster::grey_raster } else { crate::pathraster::raster };
        crate::pathraster::start_at_outlines(&mut polys, canvas as f64, (!scaled).then_some((x0, y0)));
        let raster = draw(&polys, (x0, y0, w, h), dither);
        let pictures = polys.iter().any(|p| p.picture.is_some());
        // what hides the icon's hairline: shapes, and a picture that is its group's only layer and reaches past the icon, on whichever side
        let bare = |p: &crate::pathraster::Polygon| p.picture.as_ref().is_some_and(|(p, _)| layers.len() > 1 || !p.reaches_past(canvas as f64));
        let cover = polys.iter().any(bare).then(|| draw(&polys.iter().filter(|p| !bare(p)).cloned().collect::<Vec<_>>(), (x0, y0, w, h), dither));
        // in a group lit as one what lies above a picture, the lowest of several, is no part of its glass
        if pictures && look.lighting != 2 {
            let above = shapes.iter().position(|s| s.iter().any(|p| p.picture.is_some())).map_or(shapes.len(), |i| i + 1);
            shapes.truncate(above);
        }
        // the pixels each layer takes, which its field is drawn about
        let boxes: Vec<_> = outlines.iter().map(|l| crate::pathraster::bounds(l)).collect();
        // the layers whose several shapes fade as one, over a shadow
        let fades = |i: &usize| look.shadow_kind != 0 && tiles[*i].1 != 1.0 && layers[*i].iter().any(|p| p.veil.is_some());
        let apart: Vec<_> = glass.iter().map(fades).collect();
        // where a picture is all of the glass the field starts at its corner, else at the group's
        let corner = match (&shapes[..], corners.first()) {
            ([only], Some(corner)) if matches!(&only[..], [crate::pathraster::Polygon { picture: Some(_), .. }]) => *corner,
            _ => (x0 as usize, y0 as usize),
        };
        let first = [0, 1].map(|i| boxes.iter().map(|b| [b.0, b.1][i]).min().unwrap_or(0));
        let end = [0, 1].map(|i| boxes.iter().map(|b| [b.0 as i64 + b.2 as i64, b.1 as i64 + b.3 as i64][i].min(i32::MAX as i64) as i32).max().unwrap_or(canvas as i32));
        Ok(Some(GlassGroup {
            origin: (x0 as usize, y0 as usize),
            rows,
            width: w,
            height: h,
            raster,
            cover,
            // combined lighting lights the layers as one shape; without glass none is lit
            field: if flat {
                vec![0; (size + 2) * (size + 2) * 8]
            } else if look.lighting == 2 { crate::derived::group_field(&shapes, size, &corners, &boxes, &apart, margin) } else { crate::derived::field(&shapes.concat(), size, corner, true, margin) },
            shadow: crate::derived::shadow(&tiles, size),
            // tintable draws a layer-colour shadow as a neutral one (Overcast: 97.8% exact against 81.4%)
            colour_shadow: (look.shadow_kind == 2 && appearance != Appearance::Tinted).then(|| crate::derived::colour_shadow(&tiles, size)),
            translucency: look.translucency.max(0.0) as f64,
            shadow_opacity: if look.shadow_kind == 0 { 0.0 } else { look.shadow_opacity as f64 },
            opacity: look.opacity as f64,
            blend: look.blend,
            // no more than 1 is measured
            blur: (look.blur > 0.0 && !flat).then_some(look.blur.min(1.0) as f64),
            reach: [first, end],
            odd: first.map(|v| v <= 0 || v % 2 == 1),
            flat,
            specular: look.specular,
        }))
    }

    /// The settings that keep an appearance from the glass renderer, as `render_glass` has them: what a warning names when its image
    /// is drawn flat. None where something else does, a clip of several paths, say.
    pub fn unmeasured(&self, appearance: Appearance) -> Option<&'static str> {
        (!self.groups.iter().any(|g| g.shown(appearance))).then_some("a background without layers")
    }

    /// Whether a shape lit as glass only grazes the canvas's edge: a curve that runs nearly along it, or a side that stops just
    /// inside it. The light there is up to some 95,000 pixels off Xcode's (docs/clean-room/icon-renderer.md), which a
    /// warning says.
    pub fn grazes(&self, appearance: Appearance) -> bool {
        let k = Appearance::ALL.iter().position(|a| *a == appearance).unwrap();
        self.groups.iter().filter(|g| g.shown(appearance)).any(|g| {
            let lit = g.layers.iter().filter(|l| !l.looks[k].hidden && l.looks[k].glass);
            lit.into_iter().any(|l| self.shapes_of(&g.looks[k], l, k, crate::pathraster::all_filled).is_some_and(|shapes| shapes.iter().any(|s| s.grazes(CANVAS as f64))))
        })
    }

    /// The shapes of an SVG layer where they lie on the canvas, its text first changed by `read`. None for a PNG, or one that can't be read.
    fn shapes_of(&self, look: &GroupLook, l: &Layer, k: usize, read: impl Fn(&[u8]) -> Vec<u8>) -> Option<Vec<crate::pathraster::Polygon>> {
        let image = self.images.iter().find(|i| i.file == l.image && i.svg)?;
        let position = l.looks[k].position;
        let r = rect(image.width, image.height, look.position, position).ok()?;
        let size = usvg::Tree::from_data(&image.data, &usvg::Options::default()).ok()?.size();
        let by = look.position.scale * position.scale;
        let at = |x: f64, y: f64| (r.0 as f64 + x * by * image.width / size.width() as f64, r.1 as f64 + y * by * image.height / size.height() as f64);
        crate::pathraster::svg_shapes(&read(&image.data), &at).ok()
    }

    /// Where a layer's canvas ends inside the icon's, which cuts its shapes there: far outside where it doesn't.
    fn canvas_of(&self, look: &GroupLook, l: &Layer, k: usize) -> Option<(f64, f64, f64, f64)> {
        let image = self.images.iter().find(|i| i.file == l.image && i.svg)?;
        let r = rect(image.width, image.height, look.position, l.looks[k].position).ok()?;
        let by = look.position.scale * l.looks[k].position.scale;
        let (x, y, icon) = (r.0 as f64, r.1 as f64, CANVAS as f64);
        let (w, h) = (x + by * image.width, y + by * image.height);
        Some((if x > 0.0 { x } else { -FAR }, if y > 0.0 { y } else { -FAR }, if w < icon { w } else { FAR }, if h < icon { h } else { FAR }))
    }

    /// Whether a shown group's shadow has an opacity below 0.
    pub fn negative_shadow(&self, appearance: Appearance) -> bool {
        let k = Appearance::ALL.iter().position(|a| *a == appearance).unwrap();
        self.groups.iter().any(|g| g.shown(appearance) && g.looks[k].shadow_kind != 0 && g.looks[k].shadow_opacity < 0.0)
    }

    /// The PNG layers that may be stored otherwise than Xcode stores them, and in what, for the warnings that say so.
    pub fn smaller_doubts(&self) -> Vec<(&str, &'static str)> {
        let doubt = |i: &Image| crate::thumbnail::doubt(&i.data, (i.width as usize, i.height as usize), CANVAS as usize);
        self.images.iter().filter(|i| !i.svg).filter_map(|i| doubt(i).map(|d| (i.file.as_str(), d))).collect()
    }

    /// What isn't exact yet of pictures, blurs and blended shadows, for the warnings that say so: the most seen in one image that has it,
    /// of 173 icons of our own and the documents of the survey.
    pub fn material_doubts(&self, appearance: Appearance) -> Vec<&'static str> {
        let k = Appearance::ALL.iter().position(|a| *a == appearance).unwrap();
        let mut found: Vec<&'static str> = Vec::new();
        for g in self.groups.iter().filter(|g| g.shown(appearance)) {
            let look = &g.looks[k];
            let shown: Vec<_> = g.layers.iter().filter(|l| !l.looks[k].hidden).collect();
            let svgs: Vec<_> = self.images.iter().filter(|i| i.svg && shown.iter().any(|l| l.image == i.file)).map(|i| crate::pathraster::masked_or_blended(&i.data)).collect();
            let lit = shown.iter().any(|l| l.looks[k].glass);
            // the line along the edge, which a dark background has
            let line = match appearance {
                Appearance::Light => !matches!(self.fill, Fill::Automatic(..)) && self.fill.is_dark_throughout().unwrap_or(true),
                Appearance::Dark => true,
                Appearance::Tinted => false,
            };
            // none of the PNG layers measured that are larger than the icon and hide nothing leaves the line visible, as one of the icon's size does
            let hides = |i: &Image| i.opaque && i.width.max(i.height) > CANVAS as f64;
            let tests = [
                (svgs.iter().any(|s| s.0), "in an SVG layer with a mask, by how much isn't known"),
                (svgs.iter().any(|s| s.1), "in an SVG layer with a blend mode in the SVG, by how much isn't known"),
                (look.shadow_kind != 0 && look.shadow_opacity < 0.0, "where a shadow's opacity is less than 0, by more than a level in up to 53,563 of its 1,048,576 pixels and by up to 25 of 255 levels as far as measured"),
                (look.blur > 0.0 && lit, "where a group's glass blurs what lies below it, by more than a level in up to 71,330 of its 1,048,576 pixels and by up to 94 of 255 levels as far as measured"),
                (shown.iter().any(|l| self.images.iter().any(|i| i.file == l.image && !i.svg)), "along the edge and in the shadow of a PNG layer, by more than a level in up to 35,079 of its 1,048,576 pixels and by up to 138 of 255 levels as far as measured"),
                (line && shown.iter().any(|l| self.images.iter().any(|i| i.file == l.image && hides(i))), "along the icon's edge, over a PNG layer larger than the icon and without transparency, by more than a level in up to 9,871 of its 1,048,576 pixels and by up to 37 of 255 levels as far as measured"),
                (appearance != Appearance::Tinted && look.shadow_kind == 2 && shown.iter().any(|l| l.looks[k].blend != 0), "in the layer-colour shadow of a group with a blend mode on a layer, by more than a level in up to 11,497 of its 1,048,576 pixels and by up to 41 of 255 levels as far as measured"),
                (lit && look.blend == SOFT_LIGHT || shown.iter().any(|l| l.looks[k].glass && l.looks[k].blend == SOFT_LIGHT), "where a layer with glass, or its group, has the blend mode soft light, by more than a level in up to 15,533 of its 1,048,576 pixels and by up to 41 of 255 levels as far as measured"),
            ];
            found.extend(tests.into_iter().filter(|t| t.0).map(|t| t.1));
        }
        found.sort();
        found.dedup();
        found
    }

    /// What isn't settled yet at the corners and edges of the shown layers' shapes, for the warnings that say so.
    pub fn edge_doubts(&self, appearance: Appearance) -> Vec<&'static str> {
        use crate::pathraster::EdgeDoubt::*;
        let k = Appearance::ALL.iter().position(|a| *a == appearance).unwrap();
        let shown = self.groups.iter().filter(|g| g.shown(appearance)).flat_map(|g| g.layers.iter().filter(|l| !l.looks[k].hidden).map(move |l| (g, l)));
        let of = |(g, l): (&Group, &Layer)| {
            let to = self.canvas_of(&g.looks[k], l, k)?;
            let shapes = self.shapes_of(&g.looks[k], l, k, <[u8]>::to_vec)?;
            // the image's corner, where it is the layer's alone
            let corner = (g.layers.iter().filter(|l| !l.looks[k].hidden).count() == 1).then(|| crate::pathraster::bounds(&crate::pathraster::cut_to(shapes.clone(), to))).map(|b| (b.0.max(0), b.1.max(0)));
            // in Dark a layer without a fill of its own can take the background's
            let own = l.looks[k].fill.is_some() || appearance == Appearance::Dark;
            let shared = own && shapes.len() > 1 && shapes.iter().any(|p| !p.clips.is_empty());
            let alone = own && matches!(&shapes[..], [p] if p.is_rounded_rectangle());
            Some([shared.then_some((Shared, true)), alone.then_some((Alone, true))].into_iter().flatten().chain(shapes.iter().flat_map(|p| p.edge_doubts(to, corner).into_iter().map(|d| (d, p.primitive.as_ref().is_none_or(|p| p.pen.is_none()))))).collect::<Vec<_>>())
        };
        let found: Vec<_> = shown.filter_map(of).flatten().collect();
        let text = [
            (Whole, false, "in the pixel at each corner of a stroked line whose sides all lie on whole pixels, by up to 42 of 255 levels as far as measured"),
            (Soft, false, "in the pixel at each corner of a straight line on whole pixels that Xcode draws with a soft edge, by up to 2 of 255 levels as far as measured"),
            (Middle, false, "in the pixel at a corner of a stroke that lies in the middle of it, by up to all 255 levels"),
            (Told, false, "in the pixel at each corner of a straight line on whole pixels, seldom and by up to 40 of 255 levels as far as measured"),
            (Edge, false, "along the edges of a stroke that aren't on whole pixels, by up to 108 of 255 levels as far as measured"),
            (Joined, false, "in single pixels of a stroke that is curved or dashed or has corners, mostly at its ends, by up to all 255 levels"),
            (Just, false, "along the edges of a line exactly 2.5 pixels wide, by up to 111 of 255 levels as far as measured"),
            (Cut, false, "in the pixels at the corners where a layer's canvas cuts a stroke, and along the edges of all shapes of such a layer, by up to all 255 levels"),
            (Round, true, "in single pixels along the edges of a filled shape that isn't an upright rectangle, seldom and by up to 58 of 255 levels as far as measured"),
            (Thin, true, "in single pixels of a filled shape no more than 2.5 pixels wide or high, by up to 134 of 255 levels as far as measured"),
            (Near, true, "in the pixel at each corner of a filled rectangle with a side less than a hundredth of a pixel off a whole one, by up to 42 of 255 levels as far as measured"),
            (Middle, true, "in the pixel at a corner of a filled rectangle that lies in the middle of it, by up to all 255 levels"),
            (Edge, true, "along the edges of a filled rectangle that aren't on whole pixels, by up to 4 of 255 levels as far as measured"),
            (Cut, true, "in the pixels at the corners where a layer's canvas cuts a filled rectangle or a thin round shape, and along the edges of all shapes of such a layer, by up to all 255 levels"),
            (Shared, true, "along the edges of the shapes of a layer with a fill of its own where a clip path cuts one of them, and of its group's other layers, by up to 106 of 255 levels as far as measured"),
            (Alone, true, "along the edges of a rounded rectangle alone in a layer with a fill of its own, by more than a level in up to 7,339 of its 1,048,576 pixels and by up to 69 of 255 levels as far as measured"),
        ];
        text.into_iter().filter(|(d, filled, _)| found.contains(&(*d, *filled))).map(|(_, _, t)| t).collect()
    }

    /// What isn't exact yet where layers are shown in their SVG's own Display P3 colours, each with the most pixels of an image
    /// that were off in the documents measured (docs/clean-room/icon-renderer.md), for the warnings that say so.
    pub fn wide_doubts(&self, appearance: Appearance) -> Vec<(&'static str, &'static str)> {
        let k = Appearance::ALL.iter().position(|a| *a == appearance).unwrap();
        let tinted = appearance == Appearance::Tinted;
        let mut doubts = Vec::new();
        for g in self.groups.iter().filter(|g| g.shown(appearance)) {
            let shadow = g.looks[k].shadow_kind == 2 && !tinted;
            for l in g.layers.iter().filter(|l| !l.looks[k].hidden && l.looks[k].fill.is_none()) {
                let Some(image) = self.images.iter().find(|i| i.file == l.image && i.svg) else { continue };
                let any = crate::pathraster::has_p3(&image.data);
                if tinted && l.looks[k].glass && any {
                    doubts.push(("in the grey of glass shapes with Display P3 colours", "3,480"));
                } else if crate::pathraster::has_p3_stops(&image.data) {
                    doubts.push(("in the colours of an SVG's Display P3 gradients", "14,351"));
                }
                if !tinted && l.looks[k].glass && any {
                    doubts.push(("in glass shapes with Display P3 colours", "7,951"));
                }
                if shadow && any {
                    doubts.push(("in the shadow a Display P3 shape casts in its own colour", "16,298"));
                }
            }
        }
        doubts.sort_unstable();
        doubts.dedup();
        doubts
    }

    /// The document's colours whose place beside a step isn't certain in an appearance (`Fill::beside_a_step`): its background's,
    /// its layers' own fills' and, where a layer has none, its SVG's in Display P3, for the warning that says so.
    pub fn colours_beside_a_step(&self, appearance: Appearance) -> Vec<String> {
        let k = Appearance::ALL.iter().position(|a| *a == appearance).unwrap();
        let tinted = appearance == Appearance::Tinted;
        let ground: &[&Fill] = match appearance {
            Appearance::Light => &[&self.fill],
            // the light fill may be a light layer's body there
            Appearance::Dark => &[&self.fill, &self.dark_fill],
            Appearance::Tinted => &[],
        };
        let shown = self.groups.iter().filter(|g| g.shown(appearance)).flat_map(|g| &g.layers).filter(|l| !l.looks[k].hidden);
        let mut colours: Vec<String> = ground.iter().copied().chain(shown.filter_map(|l| l.looks[k].fill.as_ref())).flat_map(|f| f.beside_a_step(tinted)).collect();
        for g in self.groups.iter().filter(|g| g.shown(appearance)) {
            let own = g.layers.iter().filter(|l| !l.looks[k].hidden && l.looks[k].fill.is_none());
            let images = own.filter_map(|l| self.images.iter().find(|i| i.file == l.image && i.svg));
            let wide: Vec<_> = images.flat_map(|i| crate::pathraster::p3_plain(&i.data)).collect();
            let grey = tinted.then(|| wide.iter().any(|c| crate::glass::beyond_8_bits(*c)));
            let near = wide.iter().filter(|c| crate::glass::p3_beside_a_step(**c, grey));
            colours.extend(near.map(|c| format!("color(display-p3 {} {} {})", c[0], c[1], c[2])));
        }
        colours.sort_unstable();
        colours.dedup();
        colours
    }

    /// This actool's glass rendering of an appearance (relaxed): the
    /// document's groups of layers as `glass` models Xcode's composite,
    /// one over another, their inputs derived from the layers' polygons
    /// alone (`pathraster`, `derived`), its half values made 8-bit as
    /// Xcode's chain after the GPU does (`output`). None for a document
    /// outside what the model covers (a background without layers, a clip path of more than one path), which keeps the flat rendering.
    pub fn render_glass(&self, appearance: Appearance) -> Result<Option<GlassImage>, String> {
        self.glass_image(appearance, None)
    }

    /// `render_glass`, or for macOS the image of a size, in pixels and in points.
    fn glass_image(&self, appearance: Appearance, mac: Option<(usize, usize)>) -> Result<Option<GlassImage>, String> {
        use crate::glass::{self, BodyWeight, CanvasRims, Field, Glass, HalfImage, IosFields, RimParams};
        let mut tables = mac.map(|(out, points)| glass::MacTables::of(out, points));
        let size = tables.as_ref().map_or(CANVAS as usize, |t| t.mask.canvas.unwrap().2);
        let corner = tables.as_ref().map_or(0, |t| t.mask.canvas.unwrap().0);
        // the light fill's stop colour: Any's background, and the body of a light layer in dark; the model's dark
        // background is the system-dark gradient, its tintable one black
        let own_dark = appearance == Appearance::Dark && !matches!(self.dark_fill, Fill::SystemDark);
        let takes = if own_dark { &self.dark_fill } else { &self.fill }.glass_stops(Ink::Srgb);
        let gradient = takes.1.map(|(bottom, ramp, _)| (bottom, ramp));
        // the lowest group first, each drawn over the one before
        let mut groups = Vec::new();
        // where a group's glass blurs what is below it the picture has a pixel's margin on each side
        let k = Appearance::ALL.iter().position(|a| *a == appearance).unwrap();
        let margin = self.groups.iter().any(|g| g.shown(appearance) && g.looks[k].blur > 0.0 && g.layers.iter().any(|l| !l.looks[k].hidden && l.looks[k].glass));
        for g in self.groups.iter().rev().filter(|g| g.shown(appearance)) {
            match self.glass_group(g, appearance, margin, mac.map_or(size, |m| m.0), size)? {
                Some(g) => groups.push(g),
                None => return Ok(None),
            }
        }
        if groups.is_empty() {
            return Ok(None);
        }
        let stops = if appearance == Appearance::Light || own_dark { takes.0 } else { [0.0; 3] };
        let fields = match &mut tables { Some(t) => t.fields.take().unwrap(), None => IosFields::load() };
        // Any over a dark solid fill draws Dark's hairline in the pass: dark by the background rule of `layered`. An
        // automatic gradient draws none however dark (Storybook, and Visor's document with its fill made automatic:
        // 97.1% exact without against 96.1% with); glass off and translucency disabled keep it (Visor's variants)
        let background = match appearance {
            Appearance::Light => Some(&self.fill),
            Appearance::Dark if own_dark => Some(&self.dark_fill),
            _ => None,
        };
        let dark_fill = match background {
            Some(f) => !matches!(f, Fill::Automatic(..)) && f.is_dark_throughout()?,
            None => appearance == Appearance::Dark,
        };
        let white_fill = background.is_some_and(Fill::is_white);
        let mut glass: Option<Glass> = None;
        for g in &groups {
            glass = Some(Glass {
                appearance: match appearance {
                    Appearance::Light => glass::Appearance::Any,
                    Appearance::Dark => glass::Appearance::Dark,
                    Appearance::Tinted => glass::Appearance::Tintable,
                },
                body: BodyWeight::Formula { translucency: g.translucency, y0_doc: g.rows.0, h_doc: g.rows.1 },
                shadow_opacity: g.shadow_opacity,
                opacity: g.opacity,
                blend: g.blend,
                dark_takes_fill: false,
                dark_fill,
                white_fill,
                canvas: size,
                tex: size,
                layer: HalfImage { width: g.width, height: g.height, data: &g.raster },
                cover: g.cover.as_ref().map(|c| HalfImage { width: g.width, height: g.height, data: c }),
                layer_origin: g.origin,
                field: Field::Derived(HalfImage { width: size + 2, height: size + 2, data: &g.field }),
                shadow: &g.shadow,
                colour_shadow: g.colour_shadow.as_deref(),
                stops,
                gradient: gradient.filter(|_| appearance == Appearance::Light || own_dark),
                own_dark,
                flat: g.flat,
                specular: g.specular,
                below: glass.take().map(Box::new),
                rim: if white_fill { RimParams::over_white(size) } else { if mac.is_some() { RimParams::mac(size) } else { RimParams::standard(size) } },
                canvas_rims: CanvasRims::Fields(&fields),
                backdrop: None,
                margin: margin as usize,
            });
            if let (Some(blur), odd, reach, Some(g)) = (g.blur, g.odd, g.reach, &mut glass) {
                // in the margin there is nothing but the fill
                let on = |v: usize| v.clamp(1, size) - 1;
                let below: Vec<[f64; 3]> = (0..(size + 2) * (size + 2)).map(|i| {
                    let (x, y) = (i % (size + 2), i / (size + 2));
                    let (u, v) = (on(x), on(y));
                    if (u + 1, v + 1) == (x, y) { g.under(u, v) } else { g.fill(u, v) }
                }).collect();
                g.backdrop = Some((std::rc::Rc::new(crate::derived::blurred_below(&below, size, corner, blur, reach)), odd));
            }
        }
        let glass = glass.unwrap();
        if let Some(tables) = &tables {
            let (out, output) = (mac.unwrap().0, crate::output::Output::load());
            let mut data = Vec::with_capacity(out * out * 4);
            for y in 0..out {
                for x in 0..out {
                    let p = glass::mac_final(&glass, tables, x, y);
                    let a = p[3];
                    let c = if a > 0.0 { [p[0] / a, p[1] / a, p[2] / a] } else { [0.0; 3] };
                    let srgb = output.srgb_16(output.p3_16(c.map(crate::colour::to_half)));
                    data.extend(srgb.map(|v| output.dither_8(v, x, y)));
                    data.push(output.dither_8((a * 65535.0).round() as u16, x, y));
                }
            }
            return Ok(Some(GlassImage { image: Rgba { width: out, height: out, data }, grey: None }));
        }
        // the 8-bit image as Xcode makes it from the composite: Display P3 16-bit, sRGB 16-bit, ordered dither
        let output = crate::output::Output::load();
        let mut data = Vec::with_capacity(size * size * 4);
        let mut grey = Grey { off: 0, halves: Vec::with_capacity(size * size) };
        for y in 0..size {
            for x in 0..size {
                let p3 = output.p3_16(glass.pixel(x, y).unwrap_or([0.0; 3]).map(crate::colour::to_half));
                let srgb = output.srgb_16(p3);
                data.extend(srgb.map(|v| output.dither_8(v, x, y)));
                data.push(255);
                if appearance == Appearance::Tinted {
                    grey.off = grey.off.max(srgb.iter().max().unwrap() - srgb.iter().min().unwrap());
                    grey.halves.push(output.grey_half(p3));
                }
            }
        }
        let image = Rgba { width: size, height: size, data };
        Ok(Some(GlassImage { image, grey: (appearance == Appearance::Tinted).then_some(grey) }))
    }

    /// This actool's macOS rendering: the light one inside macOS's rounded
    /// square (824 pt on the 1024 pt canvas), transparent around it.
    pub fn render_mac(&self, size: usize, points: usize) -> Result<Option<Rgba>, String> {
        Ok(self.glass_image(Appearance::Light, Some((size, points)))?.map(|r| r.image))
    }

    pub fn render_mac_flat(&self) -> Result<Rgba, String> {
        let flat = self.render(Appearance::Light)?;
        let size = tiny_skia::IntSize::from_wh(CANVAS, CANVAS).unwrap();
        let src = tiny_skia::Pixmap::from_vec(flat.data, size).unwrap();
        let mut out = tiny_skia::Pixmap::new(CANVAS, CANVAS).unwrap();
        let (inset, side, radius) = (100.0f32, 824.0f32, 185.0f32);
        let mut pb = tiny_skia::PathBuilder::new();
        let (x0, y0, x1, y1) = (inset, inset, inset + side, inset + side);
        pb.move_to(x0 + radius, y0);
        pb.line_to(x1 - radius, y0);
        pb.quad_to(x1, y0, x1, y0 + radius);
        pb.line_to(x1, y1 - radius);
        pb.quad_to(x1, y1, x1 - radius, y1);
        pb.line_to(x0 + radius, y1);
        pb.quad_to(x0, y1, x0, y1 - radius);
        pb.line_to(x0, y0 + radius);
        pb.quad_to(x0, y0, x0 + radius, y0);
        pb.close();
        let path = pb.finish().unwrap();
        let scale = side / CANVAS as f32;
        let pattern = tiny_skia::Pattern::new(src.as_ref(), tiny_skia::SpreadMode::Pad, tiny_skia::FilterQuality::Bicubic, 1.0, tiny_skia::Transform::from_row(scale, 0.0, 0.0, scale, inset, inset));
        out.fill_path(&path, &tiny_skia::Paint { shader: pattern, anti_alias: true, ..Default::default() }, tiny_skia::FillRule::Winding, tiny_skia::Transform::identity(), None);
        // Straight alpha from premultiplied, rounding to nearest.
        let mut data = out.take();
        for p in data.chunks_exact_mut(4) {
            let a = p[3] as u32;
            for c in &mut p[..3] {
                *c = if a == 0 { 0 } else { ((*c as u32 * 255 + a / 2) / a).min(255) as u8 };
            }
        }
        Ok(Rgba { width: CANVAS as usize, height: CANVAS as usize, data })
    }
}

/// A raster's name: Xcode's `<name><size>x<size>_<appearance>_` and, in place
/// of its random UUID, process id and time, zeros, cut to CoreUI's 127
/// bytes as Xcode's are (docs/clean-room/actool.md).
pub fn raster_name(name: &str, size: u32, appearance: &str) -> String {
    let mut n = format!("{name}{size}x{size}_{appearance}_00000000-0000-0000-0000-000000000000-0-0000000000000000.png");
    n.truncate(127);
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours() {
        assert_eq!(color("extended-srgb:0.07059,0.08235,0.10588,1.00000").unwrap(), Color { space: 4, components: vec![0.071, 0.082, 0.106, 1.0] });
        assert_eq!(color("srgb:0.0625,0.0635,0.0025,0.12345").unwrap().components, vec![0.062, 0.064, 0.003, 0.123]);
        assert_eq!(color("extended-srgb:-0.0625,1.0625,0,1").unwrap().components, vec![-0.062, 1.062, 0.0, 1.0]);
        assert_eq!(color("gray:0.5,1").unwrap().space, 2);
        assert!(color("extended-linear-srgb:1,0,0,1").is_err());
        assert!(color("srgb:1,0,0").is_err());
    }

    fn light(svg: &str) -> bool {
        svg_is_light(format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024">{svg}</svg>"#).as_bytes()).unwrap()
    }

    /// Probes of Xcode's: which SVGs it takes as light.
    #[test]
    fn light_svgs() {
        for c in ["white", "#D9D9D9", "#FFC0C0", "#B2FFB2", "#FFFFB2", "gainsboro", "#FFF", "rgb(255,255,255)"] {
            assert!(light(&format!(r#"<rect width="9" height="9" fill="{c}"/>"#)), "{c}");
        }
        for c in ["#D8D8D8", "#FFB3B3", "#FFFF00", "#00FFFF", "lightgray", "rgba(0,0,0,0)"] {
            assert!(!light(&format!(r#"<rect width="9" height="9" fill="{c}"/>"#)), "{c}");
        }
        assert!(!light(r#"<rect width="9" height="9"/>"#));
        assert!(light(r#"<g fill="black"><rect width="9" height="9" fill="white"/></g>"#));
        assert!(light(r#"<rect width="9" height="9" fill="black" style="fill:white"/>"#));
        assert!(!light(r#"<rect width="9" height="9" style="fill:white;fill:color(display-p3 0 0 0)"/>"#));
        assert!(!light(r#"<rect width="9" height="9" fill="white"/><rect width="9" height="9" fill="black" style="display:none"/>"#));
        assert!(light(r#"<defs><rect id="r" width="9" height="9" fill="black"/></defs><rect width="9" height="9" fill="white"/>"#));
        assert!(light(r#"<clipPath id="c"><rect width="9" height="9" fill="black"/></clipPath><rect width="9" height="9" fill="white" clip-path="url(#c)"/>"#));
        assert!(light(r#"<rect width="9" height="9" fill="none"/>"#));
        assert!(!light(r#"<line x2="9" y2="9" stroke="white"/>"#));
        assert!(!light(r#"<defs><linearGradient id="g"><stop offset="0"/><stop offset="1" stop-color="white"/></linearGradient></defs><rect width="9" height="9" fill="url(#g)"/>"#));
    }

    /// Probes of Xcode's: which SVGs with a style sheet or a <use> it takes as light.
    #[test]
    fn light_svgs_with_styles_and_uses() {
        let r = r#"width="9" height="9""#;
        assert!(light(&format!(r#"<style>.a{{fill:#fff}}</style><rect class="a" {r}/>"#)));
        assert!(light(&format!(r#"<style>rect{{fill:#fff}}</style><rect {r}/>"#)));
        assert!(!light(&format!(r#"<style>.a{{fill:#fff}}</style><rect {r}/>"#)));
        // where Xcode and the SVG standard differ, or what isn't established, is refused
        for svg in [
            format!(r#"<rect class="a" {r}/><style>.a{{fill:#fff}}</style>"#),
            format!(r#"<style>.a{{fill:#fff}}</style><rect class="a" {r} fill="black"/>"#),
            format!(r##"<style>#a{{fill:#fff}}</style><rect id="a" {r}/>"##),
            format!(r##"<defs><rect id="a" {r} fill="black"/></defs><use href="#a" fill="white"/>"##),
        ] {
            assert!(svg_is_light(format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024">{svg}</svg>"#).as_bytes()).is_err(), "{svg}");
        }
        assert!(light(&format!(r##"<defs><rect id="a" {r}/></defs><use href="#a" fill="white"/>"##)));
    }

    fn object(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    /// Settings by appearance; a plain key beside them wins (probes of every key).
    #[test]
    fn specializations() {
        let ios = Platform { mac: false };
        let specs = serde_json::json!([{"value": "normal"}, {"appearance": "dark", "value": "multiply"}]);
        let blends = |o: &Map<String, Value>| Appearance::ALL.map(|a| blend_mode(o, a, ios).unwrap() != 0);
        let by_appearance = blends(&object(serde_json::json!({"blend-mode-specializations": specs})));
        assert_eq!(by_appearance, Appearance::ALL.map(|a| a == Appearance::Dark));
        assert_eq!(blends(&object(serde_json::json!({"blend-mode": "normal", "blend-mode-specializations": specs}))), [false; 3]);
        assert_eq!(blends(&object(serde_json::json!({"blend-mode": "multiply"}))), [true; 3]);
        assert!(blend_mode(&object(serde_json::json!({"blend-mode": "no such"})), Appearance::Light, ios).is_err());
        // "none" is no fill, yet one of the layer's own
        let look = layer_look(&object(serde_json::json!({"fill": "none"})), Appearance::Dark, ios).unwrap();
        assert!(look.fill.is_none() && look.fill_for_appearance);
    }

    #[test]
    fn svg_lengths() {
        assert_eq!(svg_length("50%", Some(300.0)).unwrap(), 150.0);
        assert_eq!(svg_length("24px", Some(300.0)).unwrap(), 24.0);
        assert!(svg_length("50%", None).is_err());
    }

    /// One white colour of two makes a background white; a grey is sRGB's of its number.
    #[test]
    fn two_colour_backgrounds() {
        let f = |v: Value| fill(&v).unwrap().unwrap();
        assert!(f(serde_json::json!({"linear-gradient": ["display-p3:1,1,1,1", "display-p3:0.8,0.86,0.95,1"]})).is_white());
        assert!(f(serde_json::json!({"linear-gradient": ["display-p3:0.8,0.86,0.95,1", "display-p3:1,1,1,1"]})).is_white());
        assert!(!f(serde_json::json!({"linear-gradient": ["srgb:0.2,0.45,0.8,1", "srgb:0.85,0.3,0.15,1"]})).is_white());
        assert_eq!(f(serde_json::json!({"solid": "gray:0.6,1"})).glass_stops(Ink::Srgb).0, f(serde_json::json!({"solid": "srgb:0.6,0.6,0.6,1"})).glass_stops(Ink::Srgb).0);
    }

    #[test]
    fn rects() {
        let p = Position::default();
        assert_eq!(rect(401.0, 301.0, p, p).unwrap(), (311, 361, 401, 301));
        assert_eq!(rect(250.5, 100.25, p, p).unwrap(), (386, 461, 250, 100));
        assert_eq!(rect(1024.0, 1024.0, p, Position { scale: 0.333, tx: 10.4, ty: -20.6 }).unwrap(), (351, 320, 341, 341));
        assert_eq!(rect(401.0, 301.0, p, Position { scale: 1.5, tx: 0.5, ty: 0.5 }).unwrap(), (211, 286, 602, 452));
        assert_eq!(rect(1024.0, 1024.0, Position { scale: 0.5, tx: 0.0, ty: 100.0 }, Position { scale: 0.5, tx: 100.0, ty: 0.0 }).unwrap(), (434, 484, 256, 256));
        assert_eq!(rect(1024.0, 1024.0, p, Position { scale: 2.0, tx: 0.0, ty: 0.0 }).unwrap(), (-512, -512, 2048, 2048));
    }

    /// The relaxed glass rendering of Visor's document (tests/actool_icon/cases/C-Visor) against Xcode's captured composite
    /// when `GLASS_DUMPS_VISOR` names its capture folder: the 1024 Any image within one 8-bit level of the capture's rounded
    /// values on 99% of its pixels (the dither moves half of them by one), byte-exact against Xcode's own image on 90% when
    /// that is beside the capture (docs/clean-room/icon-renderer.md), its Dark and Tintable images rendered too.
    #[test]
    fn visor_document_renders_glass() {
        let (Ok(dir), Ok(root)) = (std::env::var("GLASS_DUMPS_VISOR"), std::env::var("CARGO_MANIFEST_DIR")) else { return };
        // the crate's directory at run time (cargo sets it; Bazel's rust_test refuses it compiled in)
        let doc = Path::new(&root).join("../../../../tests/actool_icon/cases/C-Visor/Visor.icon");
        let document = read(&doc, "Visor", Platform { mac: false }).unwrap();
        let any = document.render_glass(Appearance::Light).unwrap().expect("Visor's document is within the glass model").image;
        assert_eq!((any.width, any.height), (1024, 1024));
        let target = std::fs::read_dir(&dir).unwrap().filter_map(Result::ok).map(|e| e.path()).find(|p| p.file_name().unwrap().to_str().unwrap().starts_with("pass039-")).unwrap();
        let target = std::fs::read(target).unwrap();
        let (mut exact, mut within1, mut n) = (0, 0, 0);
        for y in (0..1024).step_by(4) {
            for x in (0..1024).step_by(4) {
                let o = (y * 1024 + x) * 8;
                let t: Vec<u8> = (0..3).map(|j| (crate::colour::half_to_f64(u16::from_le_bytes([target[o + j * 2], target[o + j * 2 + 1]])).clamp(0.0, 1.0) * 255.0).round() as u8).collect();
                let m = &any.data[(y * 1024 + x) * 4..][..3];
                n += 1;
                exact += (m == t.as_slice()) as usize;
                within1 += (0..3).all(|j| (m[j] as i32 - t[j] as i32).abs() <= 1) as usize;
            }
        }
        // the dither moves about half of the pixels one level off the composite's rounding
        eprintln!("Visor document, relaxed glass rendering: exact 8-bit {exact}/{n} against the composite rounded, within one level {within1}/{n}");
        assert!(within1 * 100 >= n * 98);
        // against Xcode's own 8-bit image when it is beside the capture (the Flattened folder's ios_any.png as raw RGBA)
        if let Ok(master) = std::fs::read(Path::new(&dir).join("visor-ios-any.rgba")) {
            let same = (0..1024 * 1024).filter(|i| any.data[i * 4..i * 4 + 3] == master[i * 4..i * 4 + 3]).count();
            eprintln!("Visor document, relaxed glass rendering: {same}/1048576 pixels byte-exact against Xcode's image");
            assert!(same * 100 >= 1024 * 1024 * 90);
        }
        for a in [Appearance::Dark, Appearance::Tinted] {
            assert!(document.render_glass(a).unwrap().is_some());
        }
    }

    /// data/mac_icons.txt: pixels of Xcode's macOS images of icons of our own, each of which one of the rules for the small canvases puts right.
    #[test]
    fn mac_pixels() {
        let doc = std::env::temp_dir().join(format!("mac-{}.icon", std::process::id()));
        let assets = doc.join("Assets");
        let (mut name, mut wrong, mut count) = ("", Vec::new(), 0);
        for line in include_str!("../data/mac_icons.txt").lines().filter(|l| !l.starts_with('#')) {
            let (kind, rest) = line.split_once(' ').unwrap();
            let (first, rest) = rest.split_once(' ').unwrap();
            match kind {
                "icon" => {
                    let _ = std::fs::remove_dir_all(&doc);
                    std::fs::create_dir_all(&assets).unwrap();
                    std::fs::write(doc.join("icon.json"), rest).unwrap();
                    name = first;
                }
                "file" if first.ends_with(".png") => std::fs::write(assets.join(first), (0..rest.len() / 2).map(|i| u8::from_str_radix(&rest[2 * i..2 * i + 2], 16).unwrap()).collect::<Vec<_>>()).unwrap(),
                "file" => std::fs::write(assets.join(first), rest).unwrap(),
                _ => {
                    let (size, points) = first.split_once('/').unwrap_or((first, first));
                    let (size, points): (usize, usize) = (size.parse().unwrap(), points.parse().unwrap());
                    let image = read(&doc, "Icon", Platform { mac: true }).unwrap().render_mac(size, points).unwrap().unwrap().to_bgra();
                    let (rule, pixels) = rest.split_once(": ").unwrap();
                    for pixel in pixels.split(' ') {
                        let (at, xcode) = pixel.split_once(':').unwrap();
                        let (x, y) = at.split_once(',').unwrap();
                        let o = (y.parse::<usize>().unwrap() * size + x.parse::<usize>().unwrap()) * 4;
                        let ours = [2, 1, 0, 3].map(|c| format!("{:02x}", image.data[o + c])).concat();
                        count += 1;
                        if ours != xcode {
                            wrong.push(format!("{name} at {first}, {rule}: ({at}) is {ours}, Xcode's {xcode}"));
                        }
                    }
                }
            }
        }
        std::fs::remove_dir_all(&doc).unwrap();
        assert!(count > 0 && wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// Which colours the warning names: those of an untouched set that weren't Xcode's, and not white, black or a plain blue.
    #[test]
    fn colours_beside_steps() {
        let near = |kind: &str, c: &str, grey: bool| !fill(&serde_json::json!({kind: format!("srgb:{c},1.00000")})).unwrap().unwrap().beside_a_step(grey).is_empty();
        for c in ["0.72000,0.44000,0.03500", "0.57500,0.00700,0.54500", "0.68900,0.49000,0.62000", "0.00400,0.48000,0.19200"] {
            assert!(near("solid", c, false), "{c}");
        }
        // three whose product with the matrix is the thing beside a step: up to three places below it, where Xcode's isn't
        for c in ["0.66178,0.87974,0.21238", "0.72900,0.30300,0.49200", "0.62300,0.38100,0.32500"] {
            assert!(near("solid", c, false), "{c}");
        }
        assert!(!near("solid", "0.66178,0.87974,0.22238", false));
        let greys = ["0.08700,0.29200,0.28700", "0.22900,0.05700,0.20100", "0.51400,0.81900,0.03300", "0.51400,0.81900,0.00100"];
        for c in greys.into_iter().chain(["0.00400,0.48000,0.19200", "0.00100,0.93100,0.16200", "0.51400,0.81900,0.00900", "0.80600,0.98700,0.15000"]) {
            assert!(near("solid", c, true), "{c}");
        }
        for c in ["0.00000,0.00000,0.00000", "1.00000,1.00000,1.00000", "1.00000,0.00000,0.00000", "0.20000,0.40000,0.60000"] {
            assert!(!near("solid", c, false) && !near("solid", c, true) && !near("automatic-gradient", c, false), "{c}");
        }
    }

    /// The warnings a document's Display P3 colours give, by appearance: none for flat shapes of plain colours, but for one beside a step.
    #[test]
    fn wide_colours_in_doubt() {
        let plain = r#"<rect width="9" height="9" fill="color(display-p3 0.2 0.7 0.4)"/>"#;
        let ramp = r##"<linearGradient id="g"><stop stop-color="color(display-p3 1 0 0)"/><stop offset="1" stop-color="#0000FF"/></linearGradient><rect width="9" height="9" fill="url(#g)"/>"##;
        let document = |body: &str, glass: bool, shadow: &str, case: &str| {
            let doc = std::env::temp_dir().join(format!("wide-{case}-{}.icon", std::process::id()));
            std::fs::create_dir_all(doc.join("Assets")).unwrap();
            std::fs::write(doc.join("Assets/a.svg"), format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024">{body}</svg>"#)).unwrap();
            let layer = serde_json::json!({"image-name": "a.svg", "name": "a", "glass": glass});
            let group = serde_json::json!({"layers": [layer], "shadow": {"kind": shadow, "opacity": 0.5}});
            std::fs::write(doc.join("icon.json"), serde_json::json!({"fill": {"solid": "srgb:0.2,0.4,0.6,1"}, "groups": [group], "supported-platforms": {"squares": "shared"}}).to_string()).unwrap();
            let document = read(&doc, "Icon", Platform { mac: false }).unwrap();
            std::fs::remove_dir_all(&doc).unwrap();
            document
        };
        let doubts = |body: &str, glass: bool, shadow: &str, case: &str| {
            let document = document(body, glass, shadow, case);
            [Appearance::Light, Appearance::Tinted].map(|a| document.wide_doubts(a).iter().map(|(_, pixels)| *pixels).collect::<Vec<_>>())
        };
        // one that wasn't Xcode's
        let near = plain.replace("0.2 0.7 0.4", "0.9467 0.2827 0.332");
        assert_eq!(document(&near, false, "neutral", "near").colours_beside_a_step(Appearance::Light), ["color(display-p3 0.9467 0.2827 0.332)"]);
        assert!(document(plain, false, "neutral", "far").colours_beside_a_step(Appearance::Light).is_empty());
        assert_eq!(doubts(plain, false, "neutral", "flat"), [vec![], Vec::<&str>::new()]);
        assert_eq!(doubts(plain, true, "neutral", "glass"), [vec!["7,951"], vec!["3,480"]]);
        assert_eq!(doubts(plain, true, "layer-color", "shadow"), [vec!["7,951", "16,298"], vec!["3,480"]]);
        assert_eq!(doubts(ramp, false, "neutral", "ramp"), [vec!["14,351"], vec!["14,351"]]);
        assert_eq!(doubts(r##"<rect width="9" height="9" fill="#3366CC"/>"##, true, "layer-color", "srgb"), [vec![], Vec::<&str>::new()]);
    }

    /// Which colours a light layer over a green icon has in the catalog, for light and for dark.
    #[test]
    fn light_layers_in_dark() {
        let doc = std::env::temp_dir().join(format!("light-{}.icon", std::process::id()));
        std::fs::create_dir_all(doc.join("Assets")).unwrap();
        std::fs::write(doc.join("Assets/a.svg"), r##"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024"><circle cx="400" cy="400" r="99" fill="#FFFFFF"/></svg>"##).unwrap();
        let mut fills = |group: serde_json::Value, layer: serde_json::Value| {
            let (mut g, mut l) = (group, layer);
            (l["image-name"], l["name"], l["fill"]) = ("a.svg".into(), "a".into(), serde_json::json!({"solid": "srgb:0.95,0.95,1,1"}));
            g["layers"] = serde_json::json!([l]);
            std::fs::write(doc.join("icon.json"), serde_json::json!({"fill": {"solid": "srgb:0.5,0.9,0.6,1"}, "groups": [g], "supported-platforms": {"squares": "shared"}}).to_string()).unwrap();
            let drawn = read(&doc, "Icon", Platform { mac: false }).unwrap().layered().unwrap();
            // Color-1 is white, 2 the icon's, 3 and 4 dark's, 5 the layer's
            [4, 1].map(|appearance| {
                let of = |r: &&Rendition| r.attrs.contains(&(car::ATTR_PART, PART_ICON_GROUP)) && r.attrs.contains(&(car::ATTR_APPEARANCE, appearance));
                let csi = &drawn.renditions.iter().find(of).unwrap().csi;
                let at = csi.windows(6).position(|w| w == b"Color-").unwrap();
                csi[at + 6] - b'0'
            })
        };
        let dark = |key: &str, value: f64| serde_json::json!({key: [{"value": 1}, {"appearance": "dark", "value": value}]});
        let mode = |appearance: &str| serde_json::json!({"blend-mode-specializations": [{"value": "normal"}, {"appearance": appearance, "value": "normal"}]});
        let none = || serde_json::json!({});
        assert_eq!(fills(none(), none()), [5, 2]);
        assert_eq!(fills(serde_json::json!({"opacity": 0.5}), none()), [5, 2]);
        for value in [0.42, 1.0] {
            assert_eq!(fills(dark("opacity-specializations", value), none()), [5, 5]);
            assert_eq!(fills(none(), dark("opacity-specializations", value)), [5, 5]);
        }
        assert_eq!((fills(mode("dark"), none()), fills(none(), mode("dark"))), ([5, 5], [5, 5]));
        assert_eq!((fills(mode("tinted"), none()), fills(none(), mode("tinted"))), ([5, 2], [5, 2]));
        assert_eq!(fills(serde_json::json!({"blur-material": 1}), serde_json::json!({"blend-mode": "multiply"})), [5, 2]);
        std::fs::remove_dir_all(&doc).unwrap();
    }

    /// Each doubt about pictures, blurs, blended shadows and soft light is said where its setting is, and only there.
    #[test]
    fn doubts_of_materials() {
        let doubts = |group: &str, layer: &str, image: &str| {
            let doc = std::env::temp_dir().join(format!("material-{}.icon", std::process::id()));
            std::fs::create_dir_all(doc.join("Assets")).unwrap();
            std::fs::write(doc.join("Assets/a.svg"), r##"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024"><rect width="9" height="9" fill="#3366CC"/></svg>"##).unwrap();
            let mut encoder = png::Encoder::new(std::fs::File::create(doc.join("Assets/a.png")).unwrap(), 512, 512);
            encoder.set_color(png::ColorType::Rgba);
            encoder.write_header().unwrap().write_image_data(&[128; 512 * 512 * 4]).unwrap();
            std::fs::write(doc.join("icon.json"), format!(r#"{{"groups": [{{"layers": [{{"image-name": "{image}", "name": "a"{layer}}}]{group}}}], "supported-platforms": {{"squares": "shared"}}}}"#)).unwrap();
            let document = read(&doc, "Icon", Platform { mac: false }).unwrap();
            std::fs::remove_dir_all(&doc).unwrap();
            document.material_doubts(Appearance::Light).iter().map(|d| d.split(", by more").next().unwrap()).collect::<Vec<_>>()
        };
        let none = Vec::<&str>::new();
        let soft = "where a layer with glass, or its group, has the blend mode soft light";
        assert_eq!(doubts("", "", "a.svg"), none);
        assert_eq!(doubts("", "", "a.png"), ["along the edge and in the shadow of a PNG layer"]);
        assert_eq!(doubts(r#", "blur-material": 0.5"#, "", "a.svg"), ["where a group's glass blurs what lies below it"]);
        assert_eq!(doubts(r#", "blur-material": 0.5"#, r#", "glass": false"#, "a.svg"), none);
        assert_eq!(doubts(r#", "shadow": {"kind": "layer-color", "opacity": 0.5}"#, r#", "blend-mode": "screen""#, "a.svg"), ["in the layer-colour shadow of a group with a blend mode on a layer"]);
        assert_eq!(doubts(r#", "blend-mode": "soft-light""#, "", "a.svg"), [soft]);
        assert_eq!(doubts("", r#", "blend-mode": "soft-light""#, "a.svg"), [soft]);
        assert_eq!(doubts("", r#", "blend-mode": "soft-light", "glass": false"#, "a.svg"), none);
        assert_eq!(doubts("", r#", "blend-mode": "hard-light""#, "a.svg"), none);
        // Xcode's draws a blur beyond 0 to 1 as the nearest of the two, a translucency below 0 as none and one above 1 as it is
        assert_eq!(doubts(r#", "blur-material": 1000"#, "", "a.svg"), ["where a group's glass blurs what lies below it"]);
        assert_eq!(doubts(r#", "blur-material": -0.5"#, "", "a.svg"), none);
        assert_eq!(doubts(r#", "translucency": {"enabled": true, "value": 1.5}"#, "", "a.svg"), none);
        assert_eq!(doubts(r#", "shadow": {"kind": "neutral", "opacity": 1.5}"#, "", "a.svg"), none);
        assert_eq!(doubts(r#", "shadow": {"kind": "neutral", "opacity": -0.5}"#, "", "a.svg"), ["where a shadow's opacity is less than 0"]);
        assert_eq!(doubts(r#", "opacity": 1.0"#, r#", "opacity": 0.0"#, "a.svg"), none);
    }

    /// A PNG layer without transparency and larger than the icon is warned of for the line along a dark icon's edge, and no other.
    #[test]
    fn doubts_of_the_line_under_a_picture() {
        let doc = std::env::temp_dir().join(format!("line-{}.icon", std::process::id()));
        std::fs::create_dir_all(doc.join("Assets")).unwrap();
        let doubted = |width: u32, last: u8, fill: &str, appearance: Appearance| {
            let mut encoder = png::Encoder::new(std::fs::File::create(doc.join("Assets/a.png")).unwrap(), width, 512);
            encoder.set_color(png::ColorType::Rgba);
            let mut data = vec![255; width as usize * 512 * 4];
            *data.last_mut().unwrap() = last;
            encoder.write_header().unwrap().write_image_data(&data).unwrap();
            std::fs::write(doc.join("icon.json"), format!(r#"{{"fill": {{"solid": "{fill}"}}, "groups": [{{"layers": [{{"image-name": "a.png", "name": "a"}}]}}], "supported-platforms": {{"squares": "shared"}}}}"#)).unwrap();
            read(&doc, "Icon", Platform { mac: false }).unwrap().material_doubts(appearance).iter().any(|d| d.starts_with("along the icon's edge, over a PNG layer larger"))
        };
        let (light, dark) = ("srgb:0.9,0.9,0.9,1", "srgb:0.1,0.1,0.1,1");
        assert!(doubted(1025, 255, light, Appearance::Dark));
        assert!(!doubted(1024, 255, light, Appearance::Dark));
        assert!(!doubted(1025, 254, light, Appearance::Dark));
        assert!(doubted(1025, 255, dark, Appearance::Light));
        assert!(!doubted(1025, 255, light, Appearance::Light));
        assert!(!doubted(1025, 255, dark, Appearance::Tinted));
        std::fs::remove_dir_all(&doc).unwrap();
    }

    /// A rounded rectangle is warned of where it is alone in a layer with a fill of its own, and only there.
    #[test]
    fn doubts_of_rounded_rectangles() {
        let doc = std::env::temp_dir().join(format!("rounded-{}.icon", std::process::id()));
        std::fs::create_dir_all(doc.join("Assets")).unwrap();
        let doubted = |shapes: &str, layer: &str, appearance: Appearance| {
            std::fs::write(doc.join("Assets/a.svg"), format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" fill="#3366CC">{shapes}</svg>"##)).unwrap();
            std::fs::write(doc.join("icon.json"), format!(r#"{{"groups": [{{"layers": [{{"image-name": "a.svg", "name": "a"{layer}}}]}}], "supported-platforms": {{"squares": "shared"}}}}"#)).unwrap();
            read(&doc, "Icon", Platform { mac: false }).unwrap().edge_doubts(appearance).iter().any(|d| d.starts_with("along the edges of a rounded rectangle alone in a layer with a fill"))
        };
        let (round, square) = (r#"<rect x="300.3" y="280.7" width="330.4" height="260.9" rx="22"/>"#, r#"<rect x="300.3" y="280.7" width="330.4" height="260.9"/>"#);
        let fill = r#", "fill": {"solid": "srgb:1,0,0,1"}"#;
        assert!(doubted(round, fill, Appearance::Light));
        assert!(doubted(round, "", Appearance::Dark));
        assert!(!doubted(round, "", Appearance::Light));
        assert!(!doubted(square, fill, Appearance::Light));
        assert!(!doubted(&format!("{round}{square}"), fill, Appearance::Light));
        std::fs::remove_dir_all(&doc).unwrap();
    }

    /// A document with a colour that isn't read is refused by its name, also where a layer's own fill would cover it: usvg would
    /// fill its shapes black, and leave its strokes out.
    #[test]
    fn unread_colours_refused() {
        let doc = std::env::temp_dir().join(format!("unread-{}.icon", std::process::id()));
        std::fs::create_dir_all(doc.join("Assets")).unwrap();
        let refused = |colour: &str, layer: serde_json::Value| {
            std::fs::write(doc.join("Assets/a.svg"), format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024"><rect width="9" height="9" stroke="{colour}"/></svg>"#)).unwrap();
            std::fs::write(doc.join("icon.json"), serde_json::json!({"fill": {"solid": "srgb:0.2,0.4,0.6,1"}, "groups": [{"layers": [layer]}], "supported-platforms": {"squares": "shared"}}).to_string()).unwrap();
            read(&doc, "Icon", Platform { mac: false }).err()
        };
        let plain = serde_json::json!({"image-name": "a.svg", "name": "a"});
        let filled = serde_json::json!({"image-name": "a.svg", "name": "a", "fill": {"solid": "srgb:1,0,0,1"}});
        for colour in ["color(display-p3 1 0 0 / 0.5)", "color( display-p3 1 0 0)", "lab(50% 40 59.5)"] {
            for layer in [&plain, &filled] {
                let error = refused(colour, layer.clone()).unwrap();
                assert!(error.contains("a.svg") && error.contains(colour), "{error}");
            }
        }
        assert_eq!(refused("color(display-p3 1 0 0)", plain), None);
        std::fs::remove_dir_all(&doc).unwrap();
    }

    /// When a Tintable image is stored in grey: at none off, unsettled to the most any grey probe was (143), never from 162.
    #[test]
    fn grey_images() {
        let stored = |off| Grey { off, halves: Vec::new() }.stored();
        assert_eq!([0, 40, 143, 162, 176].map(stored), [Some(true), None, None, Some(false), Some(false)]);
    }

    /// White backgrounds and those just not: the lightness is Display P3's, of the colour to three decimals.
    #[test]
    fn white_backgrounds() {
        let white = |c: &str| Fill::Solid(color(&format!("extended-srgb:{c},1.00000")).unwrap()).is_white();
        for c in ["1,1,0.98", "0.98,1,1", "1,0.985,1", "1,0.985,0.985", "0.985,0.985,1", "0.985,0.995,0.995", "0.989,0.991,0.991", "0.9905,0.9905,0.9905", "1.05,1.05,1.05"] {
            assert!(white(c), "{c}");
        }
        for c in ["1,1,0.975", "1,0.98,1", "0.975,1,1", "1,0.98,0.98", "0.98,0.98,1", "0.993,0.985,0.993", "0.992,0.992,0.98", "0.99,0.99,0.99", "0.9902,0.9902,0.9902"] {
            assert!(!white(c), "{c}");
        }
    }

    #[test]
    fn names() {
        assert_eq!(sanitized("a-b.c(d)&e Gr\u{fc}\u{df}e").unwrap(), "a-b.c_d__e Gr__e");
        assert_eq!(raster_name("Icon", 1024, "UIAppearanceAny"), "Icon1024x1024_UIAppearanceAny_00000000-0000-0000-0000-000000000000-0-0000000000000000.png");
    }
}
