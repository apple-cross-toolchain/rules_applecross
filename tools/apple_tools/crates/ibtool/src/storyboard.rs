//! The supported subset of iOS and tvOS storyboards and the nibs it compiles
//! to; see docs/clean-room/ibtool.md.

use crate::fonts;
use crate::nib::{self, reference, Object, Value};
use roxmltree::{Document, Node};
use std::collections::{HashMap, HashSet};

mod collection;
mod parent;
mod segue;
mod split;
mod tab;
mod table;
mod window;

pub struct Compiled {
    /// (file name, contents) inside the .storyboardc directory.
    pub files: Vec<(String, Vec<u8>)>,
}

pub(crate) fn fail<T>(msg: impl Into<String>) -> Result<T, String> {
    Err(msg.into())
}

pub(crate) fn attr<'a>(n: Node<'a, '_>, name: &str) -> Result<&'a str, String> {
    n.attribute(name).ok_or_else(|| format!("<{}> has no {name} attribute", n.tag_name().name()))
}

pub(crate) fn children<'a, 'i>(n: Node<'a, 'i>, tag: &'a str) -> impl Iterator<Item = Node<'a, 'i>> + 'a {
    n.children().filter(move |c| c.is_element() && c.tag_name().name() == tag)
}

pub(crate) fn child<'a, 'i>(n: Node<'a, 'i>, tag: &'a str, key: &str) -> Option<Node<'a, 'i>> {
    children(n, tag).find(|c| c.attribute("key") == Some(key))
}

/// Interface Builder's own settings for how a controller is drawn while
/// editing, which compiled storyboards don't record (five probes); a
/// freeform size is another matter (see `compile`).
const EDITOR_ONLY: [&str; 9] = [
    "simulatedMetricsContainer", "simulatedNavigationBarMetrics", "simulatedStatusBarMetrics", "simulatedTabBarMetrics",
    "simulatedToolbarMetrics", "simulatedOrientationMetrics", "simulatedScreenMetrics", "freeformSimulatedSizeMetrics",
    // A split view's master size (a corpus storyboard).
    "splitViewMasterSimulatedSizeMetrics",
];

pub(crate) fn only_children(n: Node, allowed: &[&str]) -> Result<(), String> {
    for c in n.children().filter(|c| c.is_element()) {
        let editor_only = matches!(n.tag_name().name(), "viewController" | "tableViewController" | "collectionViewController" | "navigationController")
            && (EDITOR_ONLY.contains(&c.tag_name().name()) || c.has_tag_name("nil") && c.attribute("key").is_some_and(|k| k.starts_with("simulated")));
        // A view's simulated orientation too (one of the corpus's: a root
        // view and a table view).
        let editor_only = editor_only || c.has_tag_name("simulatedOrientationMetrics");
        // An empty list of gesture recognizers, or of animations (older
        // documents), is Interface Builder's alone (one probe).
        let empty_gestures = (c.has_tag_name("gestureRecognizers") || c.has_tag_name("animations")) && !c.children().any(|g| g.is_element());
        // So are a view's user guides, the canvas's (one probe).
        let empty_gestures = empty_gestures || c.has_tag_name("userGuides");
        // A view's variations go with its constraints, which compile them
        // (`excluded_constraints`).
        let variation = c.has_tag_name("variation") && allowed.contains(&"constraints");
        // An older document's frame inset is a frame (`frame_node`).
        let inset = c.has_tag_name("frame") && c.attribute("key") == Some("frameInset") && allowed.contains(&"rect");
        if !allowed.contains(&c.tag_name().name()) && !editor_only && !empty_gestures && !variation && !inset {
            return fail(format!("<{}> inside <{}> is not supported by this ibtool", c.tag_name().name(), n.tag_name().name()));
        }
    }
    Ok(())
}

/// Refuses attributes other than `allowed`, and values other than those
/// given (a `None` value accepts any).
pub(crate) fn only_attributes(n: Node, allowed: &[(&str, Option<&str>)]) -> Result<(), String> {
    // An object's name in Interface Builder's outline, and its warnings that
    // a view is misplaced or ambiguous; not compiled.
    // A bar button item's custom view, or a navigation item's title view,
    // is keyed by the item, which compiles it.
    let custom = n.parent_element().is_some_and(|p| p.has_tag_name("barButtonItem")) && n.attribute("key") == Some("customView")
        || n.parent_element().is_some_and(|p| p.has_tag_name("navigationItem")) && n.attribute("key") == Some("titleView");
    for a in n.attributes().filter(|a| !matches!(a.name(), "userLabel" | "misplaced" | "ambiguous") && !(custom && a.name() == "key")) {
        match allowed.iter().find(|(name, _)| *name == a.name()) {
            Some((_, Some(v))) if *v != a.value() => {
                return fail(format!("{}=\"{}\" on <{}> is not supported by this ibtool", a.name(), a.value(), n.tag_name().name()))
            }
            Some(_) => {}
            None => return fail(format!("the {} attribute of <{}> is not supported by this ibtool", a.name(), n.tag_name().name())),
        }
    }
    Ok(())
}

pub(crate) fn number(s: &str) -> Result<f64, String> {
    s.parse::<f64>().map_err(|_| format!("not a number: {s}"))
}

/// A CGRect, CGPoint or UIEdgeInsets archived as NIB data: a 7 (doubles)
/// followed by the components in little-endian order.
fn doubles(v: &[f64]) -> Value {
    let mut d = vec![7u8];
    for x in v {
        d.extend_from_slice(&x.to_le_bytes());
    }
    Value::Data(d)
}

/// The shortest decimal that round-trips, as NSColor archives components.
/// `x` rounded to 10 significant digits, as `%.10g` would print it.
fn significant_10(x: f64) -> f64 {
    format!("{x:.9e}").parse().unwrap()
}

/// `x` as C's `%.3g` prints it: 3 significant digits, trailing zeros
/// dropped, in exponent form (two exponent digits at least) below 1e-4.
fn general_3(x: f64) -> String {
    if x == 0.0 {
        return "0".into();
    }
    let sci = format!("{x:.2e}");
    let (mantissa, exponent) = sci.split_once('e').unwrap();
    let exponent: i32 = exponent.parse().unwrap();
    let trim = |s: String| if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
    if exponent < -4 || exponent >= 3 {
        let sign = if exponent < 0 { '-' } else { '+' };
        format!("{}e{sign}{:02}", trim(mantissa.to_string()), exponent.abs())
    } else {
        trim(format!("{x:.*}", (2 - exponent) as usize))
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Platform {
    Ios,
    Tvos,
}

/// A system colour's components as Xcode archives them, whatever the
/// document's copy says: a white and alpha, or sRGB and alpha.
enum SystemColor {
    Gray([f64; 2]),
    Rgb([f64; 4]),
}

/// iOS's system colours, as Xcode 27.0's ibtool archives them (measured).
const SYSTEM_COLORS: &[(&str, SystemColor)] = &[
    ("darkTextColor", SystemColor::Gray([0.0, 1.0])),
    ("groupTableViewBackgroundColor", SystemColor::Rgb([0.9490196078, 0.9490196078, 0.968627451, 1.0])),
    ("labelColor", SystemColor::Gray([0.0, 1.0])),
    ("lightTextColor", SystemColor::Gray([1.0, 0.6])),
    ("linkColor", SystemColor::Rgb([0.0, 0.4784313725, 1.0, 1.0])),
    ("opaqueSeparatorColor", SystemColor::Rgb([0.7764705882, 0.7764705882, 0.7843137255, 1.0])),
    ("placeholderTextColor", SystemColor::Rgb([0.2352941176, 0.2352941176, 0.262745098, 0.2980392157])),
    ("quaternaryLabelColor", SystemColor::Rgb([0.2352941176, 0.2352941176, 0.262745098, 0.1764705882])),
    ("quaternarySystemFillColor", SystemColor::Rgb([0.4549019608, 0.4549019608, 0.5019607843, 0.08])),
    // UIKit's deprecated textured background, 111, 113, 121 (a corpus
    // storyboard).
    ("scrollViewTexturedBackgroundColor", SystemColor::Rgb([0.4352941176, 0.4431372549, 0.4745098039, 1.0])),
    ("secondaryLabelColor", SystemColor::Rgb([0.2352941176, 0.2352941176, 0.262745098, 0.6])),
    ("secondarySystemBackgroundColor", SystemColor::Rgb([0.9490196078, 0.9490196078, 0.968627451, 1.0])),
    ("secondarySystemFillColor", SystemColor::Rgb([0.4705882353, 0.4705882353, 0.5019607843, 0.16])),
    ("secondarySystemGroupedBackgroundColor", SystemColor::Gray([1.0, 1.0])),
    ("separatorColor", SystemColor::Rgb([0.2352941176, 0.2352941176, 0.262745098, 0.12])),
    ("systemBackgroundColor", SystemColor::Gray([1.0, 1.0])),
    ("systemBlueColor", SystemColor::Rgb([0.0, 0.5333333333, 1.0, 1.0])),
    ("systemBrownColor", SystemColor::Rgb([0.6745098039, 0.4980392157, 0.368627451, 1.0])),
    ("systemCyanColor", SystemColor::Rgb([0.0, 0.7529411765, 0.9098039216, 1.0])),
    ("systemFillColor", SystemColor::Rgb([0.4705882353, 0.4705882353, 0.5019607843, 0.2])),
    ("systemGray2Color", SystemColor::Rgb([0.6823529412, 0.6823529412, 0.6980392157, 1.0])),
    ("systemGray3Color", SystemColor::Rgb([0.7803921569, 0.7803921569, 0.8, 1.0])),
    ("systemGray4Color", SystemColor::Rgb([0.8196078431, 0.8196078431, 0.8392156863, 1.0])),
    ("systemGray5Color", SystemColor::Rgb([0.8980392157, 0.8980392157, 0.9176470588, 1.0])),
    ("systemGray6Color", SystemColor::Rgb([0.9490196078, 0.9490196078, 0.968627451, 1.0])),
    ("systemGrayColor", SystemColor::Rgb([0.5568627451, 0.5568627451, 0.5764705882, 1.0])),
    ("systemGreenColor", SystemColor::Rgb([0.2039215686, 0.7803921569, 0.3490196078, 1.0])),
    ("systemGroupedBackgroundColor", SystemColor::Rgb([0.9490196078, 0.9490196078, 0.968627451, 1.0])),
    ("systemIndigoColor", SystemColor::Rgb([0.3803921569, 0.3333333333, 0.9607843137, 1.0])),
    ("systemMintColor", SystemColor::Rgb([0.0, 0.7843137255, 0.7019607843, 1.0])),
    ("systemOrangeColor", SystemColor::Rgb([1.0, 0.5529411765, 0.1568627451, 1.0])),
    ("systemPinkColor", SystemColor::Rgb([1.0, 0.1764705882, 0.3333333333, 1.0])),
    ("systemPurpleColor", SystemColor::Rgb([0.7960784314, 0.1882352941, 0.8784313725, 1.0])),
    ("systemRedColor", SystemColor::Rgb([1.0, 0.2196078431, 0.2352941176, 1.0])),
    ("systemTealColor", SystemColor::Rgb([0.0, 0.7647058824, 0.8156862745, 1.0])),
    ("systemYellowColor", SystemColor::Rgb([1.0, 0.8, 0.0, 1.0])),
    ("tertiaryLabelColor", SystemColor::Rgb([0.2352941176, 0.2352941176, 0.262745098, 0.2980392157])),
    ("tertiarySystemBackgroundColor", SystemColor::Gray([1.0, 1.0])),
    // A grouped table cell's background (a corpus storyboard).
    ("tableCellGroupedBackgroundColor", SystemColor::Gray([1.0, 1.0])),
    ("tertiarySystemFillColor", SystemColor::Rgb([0.462745098, 0.462745098, 0.5019607843, 0.12])),
    ("tertiarySystemGroupedBackgroundColor", SystemColor::Rgb([0.9490196078, 0.9490196078, 0.968627451, 1.0])),
    ("tintColor", SystemColor::Rgb([0.0, 0.5333333333, 1.0, 1.0])),
];

/// Colour components as Interface Builder archives them: each rounded to 10
/// significant digits, as a float followed by the double when the float
/// isn't exact, then the components as text (`%.3g`, alpha only when not 1).
fn color_components(names: &[(&'static str, &'static str)], values: &[f64]) -> (Vec<(&'static str, Value)>, Vec<u8>) {
    let values: Vec<f64> = values.iter().map(|&x| significant_10(x)).collect();
    exact_color_components(names, &values)
}

/// As `color_components`, without rounding: a named colour's components
/// are kept as the document gives them.
fn exact_color_components(names: &[(&'static str, &'static str)], values: &[f64]) -> (Vec<(&'static str, Value)>, Vec<u8>) {
    let mut keys = Vec::new();
    for (&(key, double_key), &x) in names.iter().zip(values) {
        keys.push((key, Value::Float(x as f32)));
        if (x as f32) as f64 != x {
            keys.push((double_key, Value::Double(x)));
        }
    }
    let (alpha, rest) = values.split_last().unwrap();
    let mut text: Vec<String> = rest.iter().map(|&x| general_3(x)).collect();
    if *alpha != 1.0 {
        text.push(general_3(*alpha));
    }
    (keys, text.join(" ").into_bytes())
}

const RGB_KEYS: [(&str, &str); 4] = [("UIRed", "UIRed-Double"), ("UIGreen", "UIGreen-Double"), ("UIBlue", "UIBlue-Double"), ("UIAlpha", "UIAlpha-Double")];
const GRAY_KEYS: [(&str, &str); 2] = [("UIWhite", "UIWhite-Double"), ("UIAlpha", "UIAlpha-Double")];

/// A colour's red, green and blue as Xcode converts them from `space`
/// (calibrated RGB or Display P3) to extended sRGB, in floats
/// (`colorsync`).
fn converted_rgb(space: &str, rgb: [f64; 3]) -> Result<[f64; 3], String> {
    if space == "calibratedRGB" { crate::colorsync::calibrated_rgb(rgb) } else { crate::colorsync::display_p3(rgb) }
}

fn autoresizing_mask(n: Node) -> Result<i64, String> {
    let mut m = 0;
    for (name, bit) in [("flexibleMinX", 1), ("widthSizable", 2), ("flexibleMaxX", 4), ("flexibleMinY", 8), ("heightSizable", 16), ("flexibleMaxY", 32)] {
        if n.attribute(name) == Some("YES") {
            m |= bit;
        }
    }
    Ok(m)
}

/// NSLayoutAttribute.
fn layout_attribute(name: &str) -> Result<i64, String> {
    Ok(match name {
        "left" => 1,
        "right" => 2,
        "top" => 3,
        "bottom" => 4,
        "leading" => 5,
        "trailing" => 6,
        "width" => 7,
        "height" => 8,
        "centerX" => 9,
        "centerY" => 10,
        other => return fail(format!("constraint attribute {other} is not supported by this ibtool")),
    })
}

/// What a document's nibs share: its platform, whether it is localizable
/// and colour matched (`Nib`'s fields), and its deployment target's major
/// version (`None` without one).
#[derive(Clone, Copy)]
struct Settings {
    platform: Platform,
    color_matched: bool,
    localizable: bool,
    target: Option<u32>,
}

/// A nib being built: object names, and the strings and numbers it shares.
/// Xcode's nibs hold one object per distinct string or number, encoded
/// where it is first used.
struct Nib {
    platform: Platform,
    /// Whether the storyboard is in `Base.lproj`, where Xcode makes the
    /// strings a translation replaces localizable.
    localizable: bool,
    /// The document's `colorMatched`: without it, colours' components are
    /// taken as they are rather than converted from their colour space.
    color_matched: bool,
    shared: HashMap<String, String>,
    next: usize,
    /// The views whose default variations exclude constraints, where this
    /// nib can hold them (a controller's view nib), else `None`.
    variations: Option<Vec<Variation>>,
    /// The ids of the views whose variations were compiled.
    varied: Vec<String>,
    /// Views' attributes varied by size class, where `variations` is.
    attribute_variations: Vec<AttributeVariation>,
    /// Excluded constraints, encoded where the objects list them.
    withheld: Vec<Object>,
    /// A xib's: its colours keep their components as the document gives
    /// them, where a storyboard's are rounded to 10 significant digits (one
    /// probe of each), and its views their masks (`document_mask`).
    xib: bool,
    /// Whether it is a table view cell's nib (`variation_keys`).
    cell: bool,
    /// A pre-iOS 8 xib's nib for one idiom (`Idiom`), else `None`.
    idiom: Option<Idiom>,
    /// The deployment target's major version (`Settings`).
    target: Option<u32>,
    /// Whether a bar's text attributes are being encoded, whose colours
    /// are as a modern colour-matched document has them (`text_attributes`).
    text_attributes: bool,
    /// The version of the bundle whose `runtime.nib` this is, without what
    /// that version added (`runtime_nibs`).
    runtime: Option<Bundle>,
    /// A `runtime.nib`'s named colours as trait storage (`runtime_nibs`):
    /// the view, its key path and the colour's shared key.
    named_colors: Vec<(String, &'static str, String)>,
}

/// A versioned nib bundle (`runtime_nibs`): `objects-12.3+.nib`,
/// `objects-13.0+.nib` or `objects-14.0+.nib` beside `runtime.nib`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Bundle {
    Ios12_3,
    Ios13,
    Ios14,
}

impl Bundle {
    pub fn objects(self) -> &'static str {
        match self {
            Bundle::Ios12_3 => "objects-12.3+.nib",
            Bundle::Ios13 => "objects-13.0+.nib",
            Bundle::Ios14 => "objects-14.0+.nib",
        }
    }
}

thread_local! {
    static RUNTIME: std::cell::Cell<Option<Bundle>> = const { std::cell::Cell::new(None) };
}

/// A document's nibs (`compile`), and below a version whose features it
/// uses, Xcode's nib bundle of them: each nib a directory of the nib as
/// from that version and `runtime.nib`, compiled again without them. From
/// iOS 12.3, a collection view cell's content view pinned to its edges by
/// Xcode's constraints, where the runtime nib differs (fifteen corpus xibs
/// and a storyboard at iOS 12, every nib of the storyboard so, the others'
/// two the same); from 13.0, a named colour, a view's own then trait
/// storage in the runtime nib, whether or not it differs (a corpus xib and
/// storyboard at iOS 12); from 14.0, an SF Symbol, the runtime nib the
/// same (eleven symbols in buttons and an image view, probes at iOS 12 to
/// 14 and a corpus storyboard). Two of them are refused, being
/// unestablished.
pub fn runtime_nibs<T: PartialEq>(xml: &str, minimum_deployment_target: Option<&str>, compile: impl Fn() -> Result<T, String>) -> Result<(T, Option<(Bundle, T)>), String> {
    let objects = compile()?;
    let Some(target) = minimum_deployment_target else { return Ok((objects, None)) };
    let mut parts = target.split('.').map(|p| p.parse::<u32>().map_err(|_| format!("not a deployment target: {target}")));
    let version = (parts.next().transpose()?.unwrap_or(0), parts.next().transpose()?.unwrap_or(0));
    let runtime = |bundle: Bundle| {
        RUNTIME.with(|r| r.set(Some(bundle)));
        let compiled = compile();
        RUNTIME.with(|r| r.set(None));
        compiled
    };
    let pinned = match version < (12, 3) {
        true => Some(runtime(Bundle::Ios12_3)?).filter(|r| *r != objects),
        false => None,
    };
    let doc = Document::parse(xml).map_err(|e| e.to_string())?;
    let named = version < (13, 0) && doc.descendants().any(|d| d.has_tag_name("color") && d.attribute("name").is_some() && d.attribute("catalog").is_none());
    let symbols = version < (14, 0) && doc.descendants().any(|d| !d.has_tag_name("color") && d.attribute("catalog") == Some("system"));
    match (pinned, named, symbols) {
        (Some(r), false, false) => Ok((objects, Some((Bundle::Ios12_3, r)))),
        (None, true, false) => {
            let r = runtime(Bundle::Ios13)?;
            Ok((objects, Some((Bundle::Ios13, r))))
        }
        (None, false, true) => {
            let r = runtime(Bundle::Ios14)?;
            Ok((objects, Some((Bundle::Ios14, r))))
        }
        (None, false, false) => Ok((objects, None)),
        _ => fail("a document using what two of iOS 12.3, 13 and 14 added, deploying before them, is not supported by this ibtool"),
    }
}

/// One of the nibs Xcode compiles a xib deploying before iOS 8 into: for
/// each target device a directory (`out~iphone.nib`, `out~ipad.nib`) of
/// `objects-8.0+.nib`, the xib as from iOS 8 with its size classes'
/// variations, and `runtime.nib`, the same with the variation of the
/// idiom's size classes archived and no trait storage (the iPhone's
/// compact width and regular height, the iPad's both regular). An iPad's
/// system colours are its own (`pre_ios8_pad_color`). Probes in
/// docs/clean-room/ibtool.md.
#[derive(Clone, Copy)]
pub struct Idiom {
    pub pad: bool,
    pub runtime: bool,
}

/// A system colour as an iPad's nib of a xib deploying before iOS 8 has
/// it: sRGB components whatever the colour, the colours iOS 7 lacked (and
/// a label's default text colour) all one blue; `None` for the colours not
/// measured (white, black and clear among them). Measured for every colour
/// of `SYSTEM_COLORS`.
fn pre_ios8_pad_color(name: &str) -> Option<[f64; 4]> {
    // Floats' values, archived without their doubles.
    const NEAR_WHITE: [f64; 3] = [0.9999999403953552, 1.0000001192092896, 1.0000001192092896];
    Some(match name {
        "darkTextColor" => [0.0, 0.0, 0.0, 1.0],
        "lightTextColor" => [NEAR_WHITE[0], NEAR_WHITE[1], NEAR_WHITE[2], 0.6],
        "tableCellGroupedBackgroundColor" => [NEAR_WHITE[0], NEAR_WHITE[1], NEAR_WHITE[2], 1.0],
        "groupTableViewBackgroundColor" => [0.949019730091095, 0.9490196108818054, 0.9686275124549866, 1.0],
        n if SYSTEM_COLORS.iter().any(|(c, _)| *c == n) => [-5.492533432516211e-07, 0.4599999189376831, 0.8899999856948853, 1.0],
        _ => return None,
    })
}

/// A view's constraints, some of which its default variation excludes.
/// A view's attribute (`key_path`) with a value for size classes
/// (`records`: their traits and the value) and its default.
struct AttributeVariation {
    view: String,
    key_path: &'static str,
    records: Vec<(Vec<(&'static str, i64)>, Value)>,
    default: Value,
    /// A constraint's constant: its size classes' and its default, each
    /// archived as a fresh `_NSLayoutConstraintConstant` (`records` empty).
    constants: Option<(Vec<(Vec<(&'static str, i64)>, f64)>, f64)>,
}

#[derive(Clone)]
struct Variation {
    view: String,
    /// Its constraints in the objects' order, each with the names of the
    /// items it relates.
    candidates: Vec<(String, Vec<String>)>,
    excluded: Vec<String>,
    /// Whether it has a default variation, whose record is written even
    /// when it excludes only placeholder constraints (a probe).
    default: bool,
    /// Its size classes' records, sorted by their variations' keys: the
    /// traits, the constraints added and those removed.
    classes: Vec<(Vec<(&'static str, i64)>, Vec<String>, Vec<String>)>,
    /// Its subviews, when a variation leaves some out (`SubviewVariation`).
    subviews: Option<SubviewVariation>,
}

/// A view's subviews' variations: the candidates in document order, those
/// its default variation leaves out (not among its subviews, and the first
/// record removes them), and each size class's traits with the subviews it
/// adds and removes.
#[derive(Clone)]
struct SubviewVariation {
    all: Vec<String>,
    default_removed: Vec<String>,
    classes: Vec<(Vec<(&'static str, i64)>, Vec<String>, Vec<String>)>,
}

/// The ids of the constraints `n` holds that the nib withholds: those its
/// default variation excludes, but as the device's size class includes and
/// excludes them when it has one of `n`'s (four probes): Xcode archives
/// the device's state, its records the same either way. Subviews left out
/// for the device's size class, and the device having several of the
/// view's size classes, aren't established.
fn device_withheld<'a>(nib: &Nib, n: Node<'a, '_>, excluded: &[&'a str]) -> Result<Vec<&'a str>, String> {
    let mut withheld = excluded.to_vec();
    let masks = size_masks(n)?;
    let superview = n.parent().filter(|p| p.has_tag_name("subviews")).and_then(|p| p.parent());
    let id = n.attribute("id");
    let superview_masks = match superview {
        Some(p) => size_masks(p)?,
        None => Vec::new(),
    };
    let leaving_out: Vec<&SizeMask> = superview_masks.iter().filter(|m| id.is_some_and(|id| m.subviews.contains(&id))).collect();
    // Without size classes, the device's don't matter (an Apple TV's, say).
    if masks.is_empty() && leaving_out.is_empty() {
        return Ok(withheld);
    }
    let device = device_size_classes(nib, n)?;
    let holding: Vec<&SizeMask> = masks.iter().filter(|m| traits_hold(&m.traits, device)).collect();
    let left_out = leaving_out.iter().any(|m| traits_hold(&m.traits, device));
    if left_out || holding.len() > 1 || holding.iter().any(|m| !m.subviews.is_empty()) {
        return fail("a size class's variation of subviews, or several, for the device's size classes is not supported by this ibtool");
    }
    // Xcode puts them among the subviews then (a corpus storyboard).
    if !holding.is_empty() && !default_excluded_subviews(n)?.is_empty() {
        return fail("subviews the default variation leaves out, in a view with a variation for the device's size classes, are not supported by this ibtool");
    }
    let placeholder = |c: &str| n.document().descendants().any(|d| d.has_tag_name("constraint") && d.attribute("id") == Some(c) && d.attribute("placeholder").is_some());
    for m in holding {
        withheld.retain(|c| !m.include.contains(c));
        withheld.extend(m.exclude.iter().filter(|c| !placeholder(c)));
    }
    Ok(withheld)
}

/// A size class's variation of a view's constraints and subviews
/// (`<variation key="heightClass=compact"><mask key="constraints">`): the
/// constraints it includes and excludes and the subviews it leaves out.
struct SizeMask<'a> {
    key: &'a str,
    traits: Vec<(&'static str, i64)>,
    include: Vec<&'a str>,
    exclude: Vec<&'a str>,
    subviews: Vec<&'a str>,
    /// The subviews it puts back, which the default variation leaves out.
    subviews_included: Vec<&'a str>,
    /// Whether it has a mask of constraints at all.
    constraints: bool,
}

/// A view's size classes' masks (`SizeMask`), its attributes' variations
/// aside.
fn size_masks<'a>(n: Node<'a, '_>) -> Result<Vec<SizeMask<'a>>, String> {
    let mut masks = Vec::new();
    for v in children(n, "variation").filter(|v| v.attribute("key") != Some("default") && !attribute_variation(*v)) {
        only_attributes(v, &[("key", None)])?;
        only_children(v, &["mask"])?;
        let key = attr(v, "key")?;
        let mut mask = SizeMask { key, traits: size_class_traits(key)?, include: Vec::new(), exclude: Vec::new(), subviews: Vec::new(), subviews_included: Vec::new(), constraints: false };
        for m in children(v, "mask") {
            only_attributes(m, &[("key", None)])?;
            match attr(m, "key")? {
                "constraints" => {
                    mask.constraints = true;
                    only_children(m, &["include", "exclude"])?;
                    for e in m.children().filter(|e| e.is_element()) {
                        only_attributes(e, &[("reference", None)])?;
                        let r = attr(e, "reference")?;
                        if e.has_tag_name("include") { mask.include.push(r) } else { mask.exclude.push(r) }
                    }
                }
                "subviews" => {
                    only_children(m, &["include", "exclude"])?;
                    for e in m.children().filter(|e| e.is_element()) {
                        only_attributes(e, &[("reference", None)])?;
                        let r = attr(e, "reference")?;
                        if e.has_tag_name("include") { mask.subviews_included.push(r) } else { mask.subviews.push(r) }
                    }
                }
                other => return fail(format!("a size class's variation of {other} is not supported by this ibtool")),
            }
        }
        masks.push(mask);
    }
    Ok(masks)
}

impl Nib {
    fn new(settings: Settings) -> Nib {
        let Settings { platform, color_matched, localizable, target } = settings;
        Nib { platform, color_matched, localizable, shared: HashMap::new(), next: 0, variations: None, varied: Vec::new(), attribute_variations: Vec::new(), withheld: Vec::new(), xib: false, cell: false, idiom: None, target, text_attributes: false, runtime: RUNTIME.with(|r| r.get()), named_colors: Vec::new() }
    }

    /// The settings it was made with, for another nib of the document.
    fn settings(&self) -> Settings {
        Settings { platform: self.platform, color_matched: self.color_matched, localizable: self.localizable, target: self.target }
    }

    /// Whether the document deploys before iOS `major` (`None`: unknown,
    /// without a target).
    fn before(&self, major: u32) -> Option<bool> {
        self.target.map(|t| t < major)
    }

    /// Whether the document compiles as a storyboard does: a storyboard,
    /// or a xib deploying before iOS 17, whose views keep the masks a
    /// storyboard's do (`document_mask`), have its device's size classes
    /// (`device_size_classes`) and its date pickers (corpus xibs at iOS 12
    /// to 18, probes at iOS 13 to 18). `what` names what needs a target to
    /// tell.
    fn as_storyboard(&self, what: &str) -> Result<bool, String> {
        if !self.xib {
            return Ok(true);
        }
        self.before(17).ok_or_else(|| format!("{what} in a xib needs --minimum-deployment-target for this ibtool"))
    }

    /// A colour's component as this nib keeps it.
    fn component(&self, x: f64) -> f64 {
        if self.xib { x } else { significant_10(x) }
    }

    fn fresh(&mut self) -> String {
        self.next += 1;
        format!("#{}", self.next)
    }

    fn shared(&mut self, key: String, make: impl FnOnce() -> Object) -> Value {
        if let Some(name) = self.shared.get(&key) {
            return reference(name.clone());
        }
        self.next += 1;
        let name = format!("{}{}", nib::SHARED, self.next);
        self.shared.insert(key, name.clone());
        Value::New(make().named(name))
    }

    /// The object shared under `key`, if there is one yet.
    fn existing(&self, key: &str) -> Option<Value> {
        self.shared.get(key).map(|name| reference(name.clone()))
    }

    fn string(&mut self, s: &str) -> Value {
        self.shared(format!("s:{s}"), || Object::new("NSString", vec![("NS.bytes", Value::Data(s.as_bytes().to_vec()))]))
    }

    /// A number, one object for each value and type; an integer and a
    /// double of one value are named as one (nib.rs), so that whichever is
    /// encoded first stands for both (five probes).
    fn number(&mut self, value: String, kind: char, make: impl FnOnce() -> Object) -> Value {
        let name = format!("{}n:{value}:{kind}", nib::SHARED);
        if self.shared.insert(name.clone(), name.clone()).is_some() {
            return reference(name);
        }
        Value::New(make().named(name))
    }

    fn double_number(&mut self, d: f64) -> Value {
        self.number(d.to_string(), 'd', || Object::new("NSNumber", vec![("NS.dblval", Value::Double(d))]))
    }

    /// A named image, as the nib refers to it: one placeholder per name.
    fn image(&mut self, name: &str) -> Value {
        if let Some(v) = self.existing(&format!("image:{name}")) {
            return v;
        }
        let resource = self.string(name);
        self.shared(format!("image:{name}"), || Object::new("UIImageNibPlaceholder", vec![
            ("UIImageWidth", Value::Float(1.0)),
            ("UIImageHeight", Value::Float(1.0)),
            ("UIResourceName", resource),
            ("UISystemSymbolResourceName", Value::Nil),
            ("UISymbolImageConfiguration", Value::Nil),
            ("UIResourceCatalogName", Value::Nil),
        ]))
    }

    /// A system symbol (`catalog="system"`), as the nib refers to it: a
    /// placeholder of no size naming it as a resource and a symbol, one per
    /// name (one probe).
    fn system_image(&mut self, name: &str) -> Value {
        if let Some(v) = self.existing(&format!("symbol:{name}")) {
            return v;
        }
        let (resource, symbol) = (self.string(name), self.string(name));
        self.shared(format!("symbol:{name}"), || Object::new("UIImageNibPlaceholder", vec![
            ("UIImageWidth", Value::Float(0.0)),
            ("UIImageHeight", Value::Float(0.0)),
            ("UIResourceName", resource),
            ("UISystemSymbolResourceName", symbol),
            ("UISymbolImageConfiguration", Value::Nil),
            ("UIResourceCatalogName", Value::Nil),
        ]))
    }

    /// An image by name from the document's catalog: its own, or the
    /// system's symbols.
    fn image_in(&mut self, name: &str, catalog: Option<&str>) -> Result<Value, String> {
        match catalog {
            None => Ok(self.image(name)),
            Some("system") => Ok(self.system_image(name)),
            Some(other) => fail(format!("images from the catalog {other} are not supported by this ibtool")),
        }
    }

    /// An `<imageReference>`: a system symbol, drawn as a template
    /// (`UIRenderingMode` 2), at a variable value or in a scale or
    /// hierarchical colours, its symbol configuration
    /// (docs/clean-room/ibtool.md, "Attributes of views"). Two alike in one
    /// nib weren't seen.
    fn image_reference(&mut self, r: Node) -> Result<Value, String> {
        only_attributes(r, &[("key", None), ("image", None), ("catalog", Some("system")), ("symbolScale", None), ("renderingMode", None), ("variableValue", None)])?;
        only_children(r, &["hierarchicalColors"])?;
        let name = attr(r, "image")?;
        let plain = r.attributes().all(|a| matches!(a.name(), "key" | "image" | "catalog"));
        if plain && !r.children().any(|c| c.is_element()) {
            return self.image_in(name, r.attribute("catalog"));
        }
        if r.attribute("catalog").is_none() {
            return fail("a reference to an image of the document's with a scale or rendering mode is not supported by this ibtool");
        }
        let mut values = vec![("UIImageWidth", Value::Float(0.0)), ("UIImageHeight", Value::Float(0.0))];
        values.push(("UIResourceName", self.string(name)));
        values.push(("UISystemSymbolResourceName", self.string(name)));
        let hierarchical = match r.attribute("renderingMode") {
            None => false,
            Some("template") => {
                values.push(("UIRenderingMode", Value::Int(2)));
                false
            }
            Some("hierarchical") => true,
            Some(other) => return fail(format!("a symbol's rendering mode {other} is not supported by this ibtool")),
        };
        if hierarchical != children(r, "hierarchicalColors").next().is_some() {
            return fail("a symbol's hierarchical colours without that rendering mode, or the other way round, are not supported by this ibtool");
        }
        if let Some(v) = r.attribute("variableValue") {
            if r.attribute("renderingMode") == Some("template") {
                return fail("a template symbol's variable value is not supported by this ibtool");
            }
            values.push(("UIImageVariableValue", Value::Double(number(v)?)));
        }
        let mut configuration = Vec::new();
        if let Some(scale) = r.attribute("symbolScale") {
            configuration.push(("UISymbolScale", Value::Int(symbol_scale(scale)?)));
        }
        if hierarchical {
            let mut colours = Vec::new();
            for c in children(r, "hierarchicalColors").flat_map(|h| h.children()).filter(|c| c.is_element()) {
                if !c.has_tag_name("color") {
                    return fail("a symbol's hierarchical colours that aren't colours are not supported by this ibtool");
                }
                colours.push(color(self, c)?);
            }
            configuration.push(("UIHierarchicalColors", self.array("NSArray", colours)));
            configuration.extend([
                ("UIDerivativeHierarchicalColors", Value::Bool(false)),
                ("UISpecifiedPrefersMulticolor", Value::Bool(true)),
                ("UIPrefersMulticolor", Value::Bool(false)),
                ("UISpecifiedPrefersMonochrome", Value::Bool(true)),
                ("UIPrefersMonochrome", Value::Bool(false)),
            ]);
        }
        let configuration = if configuration.is_empty() { Value::Nil } else { Value::New(Object::new("UIImageSymbolConfiguration", configuration)) };
        values.push(("UISymbolImageConfiguration", configuration));
        values.push(("UIResourceCatalogName", Value::Nil));
        // The same reference twice in a nib may be one object or two.
        let mut key: Vec<String> = r.attributes().filter(|a| a.name() != "key").map(|a| format!("{}={}", a.name(), a.value())).collect();
        key.sort();
        let key = format!("symbol reference:{}", key.join(";"));
        if self.existing(&key).is_some() {
            return fail("the same symbol with the same scale or rendering mode twice in a nib is not supported by this ibtool");
        }
        Ok(self.shared(key, || Object::new("UIImageNibPlaceholder", values)))
    }

    /// A string a translation replaces, the `property` of the object `id`:
    /// in `Base.lproj` an `NSLocalizableString` keyed `<id>.<property>`
    /// with the string as its development value. An empty string is never
    /// localized.
    fn text(&mut self, id: &str, property: &str, s: &str) -> Value {
        if !self.localizable || s.is_empty() {
            return self.string(s);
        }
        let key = self.string(&format!("{id}.{property}"));
        let dev = self.string(s);
        Value::New(Object::new("NSLocalizableString", vec![
            ("NS.bytes", Value::Data(s.as_bytes().to_vec())),
            ("NSKey", key),
            ("NSDev", dev),
        ]))
    }

    /// The nib's one empty array, encoded where first used.
    fn empty_array(&mut self) -> Value {
        self.shared("empty array".into(), || Object::new("NSArray", vec![("NSInlinedValue", Value::Bool(true))]))
    }

    fn int_number(&mut self, i: i64) -> Value {
        // Equal to a double only below 2^53.
        let value = if i.unsigned_abs() < 1 << 53 { (i as f64).to_string() } else { format!("{i}i") };
        self.number(value, 'i', || Object::new("NSNumber", vec![("NS.intval", Value::Int(i))]))
    }

    fn array(&mut self, class: &'static str, items: Vec<Value>) -> Value {
        let mut values = vec![("NSInlinedValue", Value::Bool(true))];
        values.extend(items.into_iter().map(|v| ("UINibEncoderEmptyKey", v)));
        Value::New(Object::new(class, values))
    }

    /// An `NSSet` or `NSOrderedSet` of `items` in this order: keyed
    /// `NS.object.<i>`, not inlined.
    fn set(&mut self, class: &'static str, items: Vec<Value>) -> Result<Value, String> {
        static KEYS: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| (0..1024).map(|i| format!("NS.object.{i}")).collect());
        if items.len() > KEYS.len() {
            return fail("a set of more than 1024 objects is not supported by this ibtool");
        }
        Ok(Value::New(Object::new(class, KEYS.iter().map(String::as_str).zip(items).collect())))
    }

    fn system_color(&mut self, name: &str, color: &SystemColor) -> Result<Value, String> {
        if self.idiom.is_some_and(|i| i.pad) {
            let c = pre_ios8_pad_color(name).ok_or_else(|| format!("system colour {name} on an iPad, deploying before iOS 8, is not supported by this ibtool"))?;
            let (keys, text) = exact_color_components(&RGB_KEYS, &c);
            return Ok(self.shared(format!("color:pre-ios8-pad:{c:?}"), || {
                let mut values = vec![("UIColorComponentCount", Value::Int(4))];
                values.extend(keys);
                values.push(("NSRGB", Value::Data(text)));
                values.push(("NSColorSpace", Value::Int(2)));
                Object::new("UIColor", values).with_fallback("NSColor")
            }));
        }
        let name_value = self.string(name);
        let (count, components, text_key, space) = match color {
            SystemColor::Gray(c) => (2, color_components(&GRAY_KEYS, c), "NSWhite", 4),
            SystemColor::Rgb(c) => (4, color_components(&RGB_KEYS, c), "NSRGB", 2),
        };
        Ok(self.shared(format!("color:{name}"), || {
            let mut keys = vec![("UISystemColorName", name_value), ("UIColorComponentCount", Value::Int(count))];
            keys.extend(components.0);
            keys.push((text_key, Value::Data(components.1)));
            keys.push(("NSColorSpace", Value::Int(space)));
            Object::new("UIColor", keys).with_fallback("NSColor")
        }))
    }

    /// UIViewLargeContentStoredProperties, which tvOS's views don't have.
    fn large_content(&self, values: &mut Vec<(&'static str, Value)>) {
        if self.platform == Platform::Ios {
            values.push(("UIViewLargeContentStoredProperties", Value::Nil));
        }
    }
}

/// The document's tint colour (`<color key="tintColor">` after its
/// resources), which Xcode gives each controller's root view and each
/// navigation bar without one of its own (five probes). Bars and
/// controllers whose tint isn't established are refused beside it.
fn document_tint<'a, 'i>(n: Node<'a, 'i>) -> Result<Option<Node<'a, 'i>>, String> {
    let root = n.document().root_element();
    let Some(tint) = root.children().find(|c| c.has_tag_name("color") && c.attribute("key") == Some("tintColor")) else { return Ok(None) };
    const UNKNOWN: [&str; 4] = ["tabBar", "splitViewController", "pageViewController", "searchBar"];
    if let Some(d) = root.descendants().find(|d| UNKNOWN.contains(&d.tag_name().name())) {
        return fail(format!("a document tint colour beside a <{}> is not supported by this ibtool", d.tag_name().name()));
    }
    Ok(Some(tint))
}

/// Whether a colour is an opaque white in a grey space, which some views'
/// backgrounds take as a system colour.
fn opaque_grey_white(n: Node) -> Result<bool, String> {
    let space = n.attribute("customColorSpace").or_else(|| n.attribute("colorSpace"));
    let grey = matches!(space, Some("genericGamma22GrayColorSpace" | "calibratedWhite" | "deviceWhite"));
    Ok(grey && n.attribute("white").map(number).transpose()? == Some(1.0) && n.attribute("alpha").map(number).transpose()? == Some(1.0))
}

fn color(nib: &mut Nib, n: Node) -> Result<Value, String> {
    // A system colour is Xcode's own whatever the document says: its
    // definition in the resources, or Xcode 11's fallback name and
    // components beside it.
    if let Some(name) = n.attribute("systemColor") {
        only_attributes(n, &[
            ("key", None), ("systemColor", None), ("cocoaTouchSystemColor", None), ("red", None), ("green", None),
            ("blue", None), ("white", None), ("alpha", None), ("colorSpace", None), ("customColorSpace", None),
        ])?;
        if nib.platform != Platform::Ios {
            return fail(format!("system color {name}: system colors outside iOS are not supported by this ibtool"));
        }
        let sc = &SYSTEM_COLORS.iter().find(|(c, _)| *c == name).ok_or_else(|| format!("system color {name} is not supported by this ibtool"))?.1;
        return nib.system_color(name, sc);
    }
    // Xcode 11's form names the system colour (and an older fallback), the
    // older form only a UIKit class colour; neither is declared in the
    // document. Both are archived as that system colour.
    if let Some(name) = n.attribute("xcode11CocoaTouchSystemColor").or_else(|| n.attribute("cocoaTouchSystemColor")) {
        only_attributes(n, &[("key", None), ("xcode11CocoaTouchSystemColor", None), ("cocoaTouchSystemColor", None)])?;
        if nib.platform != Platform::Ios {
            return fail(format!("system color {name}: system colors outside iOS are not supported by this ibtool"));
        }
        let sc = &SYSTEM_COLORS.iter().find(|(c, _)| *c == name).ok_or_else(|| format!("system color {name} is not supported by this ibtool"))?.1;
        return nib.system_color(name, sc);
    }
    // An AppKit system catalog colour in an iOS document is an RGB colour,
    // as Xcode resolves it: controlBackgroundColor white (a corpus
    // storyboard's button, label and collection view); others aren't
    // measured.
    if n.attribute("catalog") == Some("System") && n.attribute("colorSpace") == Some("catalog") && nib.platform == Platform::Ios {
        only_attributes(n, &[("key", None), ("name", None), ("catalog", Some("System")), ("colorSpace", Some("catalog"))])?;
        let c = match attr(n, "name")? {
            "controlBackgroundColor" => [1.0, 1.0, 1.0, 1.0],
            other => return fail(format!("the system catalog colour {other} in an iOS document is not supported by this ibtool")),
        };
        return Ok(rgb_color(nib, c.map(|x| nib.component(x))));
    }
    // A colour of the asset catalog, by name: its definition in the
    // document's resources, marked as the catalog's.
    if let Some(name) = n.attribute("name") {
        only_attributes(n, &[("key", None), ("name", None)])?;
        let key = format!("color:named:{name}");
        // Before iOS 13, a view's own background is trait storage too; one
        // in a button's background configuration isn't (`runtime_nibs`);
        // others aren't established.
        if nib.runtime == Some(Bundle::Ios13) {
            let parent = n.parent().filter(|p| p.is_element());
            match (parent.map(|p| p.tag_name().name()), n.attribute("key")) {
                (Some("backgroundConfiguration"), _) => {}
                (Some(_), Some("backgroundColor")) if parent.is_some_and(|p| frame_node(p).is_some()) && nib.variations.is_some() => {
                    let id = attr(parent.expect("matched"), "id")?;
                    nib.named_colors.push((view_name(id), "backgroundColor", key.clone()));
                }
                _ => return fail("a named colour here, deploying before iOS 13, is not supported by this ibtool"),
            }
        }
        if let Some(v) = nib.existing(&key) {
            return Ok(v);
        }
        let definition = n
            .document()
            .descendants()
            .find(|d| d.has_tag_name("namedColor") && d.attribute("name") == Some(name))
            .and_then(|d| d.children().find(|c| c.has_tag_name("color")))
            .ok_or_else(|| format!("named colour {name} without its definition in the document is not supported by this ibtool"))?;
        let space = definition.attribute("customColorSpace").or_else(|| definition.attribute("colorSpace"));
        let (count, components, text_key, text, space_code) = match space {
            Some("sRGB") => {
                only_attributes(definition, &[("red", None), ("green", None), ("blue", None), ("alpha", None), ("colorSpace", Some("custom")), ("customColorSpace", None)])?;
                let c = [number(attr(definition, "red")?)?, number(attr(definition, "green")?)?, number(attr(definition, "blue")?)?, number(attr(definition, "alpha")?)?];
                let (keys, text) = exact_color_components(&RGB_KEYS, &c);
                (4, keys, "NSRGB", text, 2)
            }
            Some("displayP3") => {
                only_attributes(definition, &[("red", None), ("green", None), ("blue", None), ("alpha", None), ("colorSpace", Some("custom")), ("customColorSpace", None)])?;
                let rgb = converted_rgb("displayP3", [number(attr(definition, "red")?)?, number(attr(definition, "green")?)?, number(attr(definition, "blue")?)?])?;
                let (keys, text) = exact_color_components(&RGB_KEYS, &[rgb[0], rgb[1], rgb[2], number(attr(definition, "alpha")?)?]);
                (4, keys, "NSRGB", text, 2)
            }
            Some("genericGamma22GrayColorSpace") => {
                only_attributes(definition, &[("white", None), ("alpha", None), ("colorSpace", Some("custom")), ("customColorSpace", None)])?;
                let c = [number(attr(definition, "white")?)?, number(attr(definition, "alpha")?)?];
                let (keys, text) = exact_color_components(&GRAY_KEYS, &c);
                (2, keys, "NSWhite", text, 4)
            }
            _ => return fail(format!("named colour {name} in this colour space is not supported by this ibtool")),
        };
        let name_value = nib.string(name);
        let mut keys = vec![("UIDynamicCatalogName", name_value), ("UIDynamicCatalogUseNibBundle", Value::Bool(true)), ("UIColorComponentCount", Value::Int(count))];
        keys.extend(components);
        keys.push((text_key, Value::Data(text)));
        keys.push(("NSColorSpace", Value::Int(space_code)));
        return Ok(nib.shared(key, || Object::new("UIColor", keys).with_fallback("NSColor")));
    }
    if !nib.color_matched {
        return unmatched_color(nib, n);
    }
    // Equal colours are one object, compared at 10 significant digits. A
    // grey is archived as given (no conversion), named when it's exactly
    // black, white or clear.
    // Calibrated white is converted to the gamma 2.2 grey (`colorsync`),
    // the result a float, archived without rounding; white comes out a
    // float's step above 1 unless it's opaque (and so `whiteColor`).
    let calibrated = n.attribute("colorSpace") == Some("calibratedWhite") || n.attribute("customColorSpace") == Some("calibratedWhite");
    // A colour-matched xib saved before toolsVersion 11019 (`old_greys`)
    // archives its greys as RGB of the grey (converted as below), none
    // named (nine probes by toolsVersion and target, a corpus xib).
    let grey = calibrated || n.attribute("customColorSpace") == Some("genericGamma22GrayColorSpace");
    if grey && old_greys(nib, n)? {
        only_attributes(n, &[("key", None), ("white", None), ("alpha", None), ("colorSpace", None), ("customColorSpace", None)])?;
        let white = number(attr(n, "white")?)?;
        let alpha = nib.component(number(attr(n, "alpha")?)?);
        if calibrated && white == 1.0 && alpha != 1.0 {
            return fail("a translucent calibrated white in a document before toolsVersion 11019 is not supported by this ibtool");
        }
        let w = if calibrated && white != 0.0 && white != 1.0 { crate::colorsync::calibrated_white(white)? } else { nib.component(white) };
        return Ok(rgb_color(nib, [w, w, w, alpha]));
    }
    if calibrated {
        only_attributes(n, &[("key", None), ("white", None), ("alpha", None), ("colorSpace", None), ("customColorSpace", Some("calibratedWhite"))])?;
        let white = number(attr(n, "white")?)?;
        let alpha = nib.component(number(attr(n, "alpha")?)?);
        if white != 0.0 && white != 1.0 {
            let converted = crate::colorsync::calibrated_white(white)?;
            let c = [converted, alpha];
            let key = format!("color:gray:{c:?}");
            if let Some(v) = nib.existing(&key) {
                return Ok(v);
            }
            let (components, text) = exact_color_components(&GRAY_KEYS, &c);
            let mut keys = vec![("UIColorComponentCount", Value::Int(2))];
            keys.extend(components);
            keys.push(("NSWhite", Value::Data(text)));
            keys.push(("NSColorSpace", Value::Int(4)));
            return Ok(nib.shared(key, || Object::new("UIColor", keys).with_fallback("NSColor")));
        }
        if white == 1.0 && alpha != 1.0 {
            let key = format!("color:calibrated-white:{alpha:?}");
            if let Some(v) = nib.existing(&key) {
                return Ok(v);
            }
            let (alpha_keys, alpha_text) = exact_color_components(&GRAY_KEYS[1..], &[alpha]);
            let mut keys = vec![("UIColorComponentCount", Value::Int(2)), ("UIWhite", Value::Float(1.0000001))];
            keys.extend(alpha_keys);
            let mut text = b"1 ".to_vec();
            text.extend(alpha_text);
            keys.push(("NSWhite", Value::Data(text)));
            keys.push(("NSColorSpace", Value::Int(4)));
            return Ok(nib.shared(key, || Object::new("UIColor", keys).with_fallback("NSColor")));
        }
    }
    if calibrated || n.attribute("customColorSpace") == Some("genericGamma22GrayColorSpace") {
        if !calibrated {
            only_attributes(n, &[("key", None), ("white", None), ("alpha", None), ("colorSpace", Some("custom")), ("customColorSpace", None)])?;
        }
        let c = [number(attr(n, "white")?)?, number(attr(n, "alpha")?)?].map(|x| nib.component(x));
        let name = match c {
            [0.0, 1.0] => Some("blackColor"),
            [1.0, 1.0] => Some("whiteColor"),
            [0.0, 0.0] => Some("clearColor"),
            _ => None,
        };
        if let Some(name) = name {
            return nib.system_color(name, &SystemColor::Gray(c));
        }
        if let Some(v) = nib.existing(&format!("color:gray:{c:?}")) {
            return Ok(v);
        }
        let (components, text) = exact_color_components(&GRAY_KEYS, &c);
        let mut keys = vec![("UIColorComponentCount", Value::Int(2))];
        keys.extend(components);
        keys.push(("NSWhite", Value::Data(text)));
        keys.push(("NSColorSpace", Value::Int(4)));
        return Ok(nib.shared(format!("color:gray:{c:?}"), || Object::new("UIColor", keys).with_fallback("NSColor")));
    }
    let space = match (n.attribute("colorSpace"), n.attribute("customColorSpace")) {
        (Some("calibratedRGB"), None) | (Some("custom"), Some("calibratedRGB")) => "calibratedRGB",
        (Some("custom"), Some("displayP3")) => "displayP3",
        _ => "sRGB",
    };
    if space != "sRGB" && old_greys(nib, n)? {
        return fail(format!("a {space} colour in a colour-matched xib saved before toolsVersion 11019 is not supported by this ibtool"));
    }
    let c = if space == "sRGB" {
        only_attributes(n, &[("key", None), ("red", None), ("green", None), ("blue", None), ("alpha", None), ("colorSpace", Some("custom")), ("customColorSpace", Some("sRGB"))])?;
        [number(attr(n, "red")?)?, number(attr(n, "green")?)?, number(attr(n, "blue")?)?, number(attr(n, "alpha")?)?].map(|x| nib.component(x))
    } else {
        only_attributes(n, &[("key", None), ("red", None), ("green", None), ("blue", None), ("alpha", None), ("colorSpace", None), ("customColorSpace", None)])?;
        let rgb = converted_rgb(space, [number(attr(n, "red")?)?, number(attr(n, "green")?)?, number(attr(n, "blue")?)?])?;
        [rgb[0], rgb[1], rgb[2], nib.component(number(attr(n, "alpha")?)?)]
    };
    let key = format!("color:rgb:{c:?}");
    if let Some(v) = nib.existing(&key) {
        return Ok(v);
    }
    let (components, text) = exact_color_components(&RGB_KEYS, &c);
    let mut keys = vec![("UIColorComponentCount", Value::Int(4))];
    keys.extend(components);
    keys.push(("NSRGB", Value::Data(text)));
    keys.push(("NSColorSpace", Value::Int(2)));
    Ok(nib.shared(key, || Object::new("UIColor", keys).with_fallback("NSColor")))
}

/// Whether a colour-matched document archives its greys as RGB (`color`):
/// one saved before toolsVersion 11019, from before Interface Builder
/// matched colours, as a xib deploying before iOS 17. There Xcode also
/// converts RGB other than sRGB differently (clamped, three probes), and
/// such a storyboard differs throughout, at any target (a probe), neither
/// of which this ibtool reproduces.
fn old_greys(nib: &Nib, n: Node) -> Result<bool, String> {
    let tools = n.document().root_element().attribute("toolsVersion").and_then(|v| v.parse::<f64>().ok());
    if !tools.is_some_and(|v| v < 11019.0) || nib.text_attributes {
        return Ok(false);
    }
    if !nib.xib {
        return fail("a colour-matched storyboard saved before toolsVersion 11019 is not supported by this ibtool");
    }
    nib.as_storyboard("a colour of a colour-matched document saved before toolsVersion 11019")
}

/// A colour in a document without `colorMatched`: archived as sRGB with
/// the document's components when they are calibrated RGB or white, which
/// aren't converted; sRGB and gamma 2.2 grey are converted to Generic RGB.
fn unmatched_color(nib: &mut Nib, n: Node) -> Result<Value, String> {
    let space = match (n.attribute("colorSpace"), n.attribute("customColorSpace")) {
        (Some("custom"), Some(s)) => s,
        (Some(s), None) => s,
        _ => return fail("<color> without a colour space is not supported by this ibtool"),
    };
    let c = match space {
        "calibratedRGB" | "sRGB" | "deviceRGB" => {
            only_attributes(n, &[("key", None), ("red", None), ("green", None), ("blue", None), ("alpha", None), ("colorSpace", None), ("customColorSpace", None)])?;
            [number(attr(n, "red")?)?, number(attr(n, "green")?)?, number(attr(n, "blue")?)?, number(attr(n, "alpha")?)?]
        }
        "calibratedWhite" | "genericGamma22GrayColorSpace" => {
            only_attributes(n, &[("key", None), ("white", None), ("alpha", None), ("colorSpace", None), ("customColorSpace", None)])?;
            // The grey becomes red, green and blue as a float.
            let w = number(attr(n, "white")?)? as f32 as f64;
            [w, w, w, number(attr(n, "alpha")?)?]
        }
        other => return fail(format!("colour space {other} without colorMatched is not supported by this ibtool")),
    };
    // sRGB and gamma 2.2 grey are converted to Generic RGB, clamped
    // (`colorsync`), and then archived as any component is, a
    // storyboard's rounded to 10 digits (18 probes, a xib and a
    // storyboard).
    let c = match space {
        // Device RGB is taken as sRGB (a corpus xib).
        "sRGB" | "deviceRGB" => {
            let rgb = crate::colorsync::srgb_to_generic([c[0], c[1], c[2]])?;
            [rgb[0], rgb[1], rgb[2], c[3]]
        }
        "genericGamma22GrayColorSpace" => {
            let w = crate::colorsync::gamma22_grey_to_generic(number(attr(n, "white")?)?)?;
            [w, w, w, c[3]]
        }
        _ => c,
    }
    .map(|x| nib.component(x));
    Ok(rgb_color(nib, c))
}

/// An RGB colour of these components as the nib keeps them, one object for
/// equal colours.
fn rgb_color(nib: &mut Nib, c: [f64; 4]) -> Value {
    let key = format!("color:rgb:{c:?}");
    if let Some(v) = nib.existing(&key) {
        return v;
    }
    let (components, text) = exact_color_components(&RGB_KEYS, &c);
    let mut keys = vec![("UIColorComponentCount", Value::Int(4))];
    keys.extend(components);
    keys.push(("NSRGB", Value::Data(text)));
    keys.push(("NSColorSpace", Value::Int(2)));
    nib.shared(key, || Object::new("UIColor", keys).with_fallback("NSColor"))
}

/// A view controller's navigation item: its title, also as an attributed
/// string without attributes, no items, and the large title mode.
/// A navigation item (`name`) of controller `vc_id`: the object, its bar
/// button items' names, their actions (selector, item, event mask: none
/// for an item's own) on the controller and their segues (with the item).
struct NavigationItem<'a, 'i> {
    value: Value,
    bar_items: Vec<String>,
    actions: Vec<(String, String, i64)>,
    segues: Vec<(Node<'a, 'i>, String)>,
    /// Actions on the first responder, when allowed.
    responder_actions: Vec<(String, String)>,
    /// Its bar button items' (id, name).
    item_ids: Vec<(String, String)>,
    /// Its bar button items' runtime attributes, as key-value pairs.
    pairs: Vec<Value>,
    /// Its title view's constraints and subviews, listed after its bar
    /// button items.
    title_parts: Vec<String>,
}

fn navigation_item<'a, 'i>(nib: &mut Nib, n: Node<'a, 'i>, name: &str, vc_id: &str) -> Result<NavigationItem<'a, 'i>, String> {
    let parts = navigation_item_with(nib, n, name, vc_id, None)?;
    if !parts.pairs.is_empty() {
        return fail("runtime attributes of a bar button item outside a controller's own navigation item are not supported by this ibtool");
    }
    if !parts.title_parts.is_empty() {
        return fail("a title view with subviews or constraints here is not supported by this ibtool");
    }
    Ok(parts)
}

/// A navigation item whose bar button items may also act on the first
/// responder (`responder`, its id): those actions come back in
/// `responder_actions`.
fn navigation_item_with<'a, 'i>(nib: &mut Nib, n: Node<'a, 'i>, name: &str, vc_id: &str, responder: Option<&str>) -> Result<NavigationItem<'a, 'i>, String> {
    only_attributes(n, &[("key", Some("navigationItem")), ("title", None), ("largeTitleDisplayMode", None), ("id", None)])?;
    let title_view = n.children().find(|c| c.is_element() && c.attribute("key") == Some("titleView"));
    for c in n.children().filter(|c| c.is_element()) {
        let single = c.has_tag_name("barButtonItem") && matches!(c.attribute("key"), Some("leftBarButtonItem" | "rightBarButtonItem" | "backBarButtonItem"));
        let list = matches!(c.tag_name().name(), "leftBarButtonItems" | "rightBarButtonItems");
        // No title is as none (two probes).
        let no_title = c.has_tag_name("nil") && c.attribute("key") == Some("title");
        if !single && !list && !no_title && Some(c) != title_view {
            return fail("navigation items with children other than back, left and right bar button items and a title view are not supported by this ibtool");
        }
    }
    let mut values = Vec::new();
    // An empty title is left out.
    if let Some(title) = n.attribute("title").filter(|t| !t.is_empty()) {
        // The attributed title holds the title's own object.
        let (first, string) = if nib.localizable {
            let Value::New(o) = nib.text(attr(n, "id")?, "title", title) else { unreachable!() };
            let name = nib.fresh();
            (Value::New(o.named(name.clone())), reference(name))
        } else {
            (nib.string(title), nib.string(title))
        };
        values.push(("UITitle", first));
        // One empty attributes dictionary serves every navigation item.
        let attributes = nib.shared("empty attributes".into(), || Object::new("NSDictionary", vec![("NSInlinedValue", Value::Bool(true))]));
        values.push(("UIAttributedTitle", Value::New(Object::new("NSAttributedString", vec![("NSString", string), ("NSAttributes", attributes)]))));
    }
    // Each side's first bar button item, then the arrays of each side's
    // items around the center item groups, the first referred to and the
    // rest defined there (a single item or a list: two probes).
    let mut bar_items = Vec::new();
    // Custom views are listed after all the items, in the same order (two
    // probes).
    let mut custom_views = Vec::new();
    let mut actions = Vec::new();
    let mut responder_actions = Vec::new();
    let mut segues = Vec::new();
    let mut item_ids = Vec::new();
    let mut pairs = Vec::new();
    let mut title_parts = Vec::new();
    // Its back item, as any other, comes first, before the other items in
    // its values and the objects, wherever the document has it (six
    // probes); one with connections or a custom view is refused.
    if let Some(b) = child(n, "barButtonItem", "backBarButtonItem") {
        if b.children().any(|c| c.is_element() && (c.has_tag_name("connections") || c.attribute("key") == Some("customView"))) {
            return fail("a back bar button item with connections or a custom view is not supported by this ibtool");
        }
        let back_name = format!("{name} backBarButtonItem");
        let object = bar_button_item(nib, b, &back_name, vc_id, &mut Vec::new(), &mut Vec::new(), None, &mut Vec::new(), None)?;
        values.push(("UIBackBarButtonItem", Value::New(object.named(back_name.clone()))));
        bar_items.push(back_name);
    }
    let mut arrays: Vec<(&str, Vec<Value>)> = Vec::new();
    for (key, list, single, array) in [
        ("leftBarButtonItem", "leftBarButtonItems", "UILeftBarButtonItem", "UILeftBarButtonItems"),
        ("rightBarButtonItem", "rightBarButtonItems", "UIRightBarButtonItem", "UIRightBarButtonItems"),
    ] {
        let mut items: Vec<Node> = child(n, "barButtonItem", key).into_iter().collect();
        for l in children(n, list) {
            only_children(l, &["barButtonItem"])?;
            items.extend(children(l, "barButtonItem"));
        }
        if items.len() > 1 && child(n, "barButtonItem", key).is_some() {
            return fail("a navigation item with both a bar button item and a list on one side is not supported by this ibtool");
        }
        let mut entries = Vec::new();
        for (i, b) in items.iter().enumerate() {
            let item_name = if i == 0 { format!("{name} {key}") } else { format!("{name} {key} {i}") };
            let object = Value::New(bar_button_item(nib, *b, &item_name, vc_id, &mut actions, &mut segues, responder, &mut responder_actions, Some(&mut pairs))?.named(item_name.clone()));
            item_ids.push((attr(*b, "id")?.to_string(), item_name.clone()));
            if i == 0 {
                values.push((single, object));
                entries.push(reference(item_name.clone()));
            } else {
                entries.push(object);
            }
            bar_items.push(item_name);
            if let Some(v) = custom_view(*b) {
                custom_views.push(view_name(attr(v, "id")?));
            }
        }
        if !entries.is_empty() {
            arrays.push((array, entries));
        }
    }
    let back = child(n, "barButtonItem", "backBarButtonItem").is_some();
    if bar_items.len() - usize::from(back) > 2 {
        let mut selectors: Vec<&String> = actions.iter().map(|a| &a.0).collect();
        selectors.sort();
        if selectors.windows(2).any(|w| w[0] == w[1]) {
            return fail("bar button items in lists sharing a selector are not supported by this ibtool");
        }
    }
    bar_items.extend(custom_views);
    let mut take = |wanted: &str| arrays.iter().position(|a| a.0 == wanted).map(|i| arrays.remove(i).1);
    if let Some(entries) = take("UILeftBarButtonItems") {
        values.push(("UILeftBarButtonItems", nib.array("NSArray", entries)));
    }
    // A title view is compiled as a bar button item's custom view is, after
    // the left items, and listed first after the item, before its bar
    // button items (six probes: a label, a button, a plain view, beside
    // either side's items and custom views). Beside a back item its place
    // isn't established.
    if let Some(v) = title_view {
        if back {
            return fail("a navigation item with both a title view and a back bar button item is not supported by this ibtool");
        }
        let other = |d: &Node| matches!(d.tag_name().name(), "connections" | "userDefinedRuntimeAttributes" | "accessibility");
        if v.attribute("customClass").is_some() || v.descendants().any(|d| other(&d)) {
            return fail("a title view with a custom class, connections, runtime attributes or accessibility is not supported by this ibtool");
        }
        let mut scene = Scene::new(vc_id, None, v, None);
        let object = subview(nib, &mut scene, v)?;
        if !scene.pairs.is_empty() || !scene.accessibility.is_empty() || !scene.actions.is_empty() {
            return fail("a title view with runtime attributes, accessibility settings or actions is not supported by this ibtool");
        }
        // Its constraints and then its subviews, one level deep, are listed
        // after the bar button items (a corpus storyboard).
        let title = view_name(attr(v, "id")?);
        for (parent, sub) in scene.subviews.iter().filter(|s| s.1 != title) {
            if parent.as_ref() != Some(&title) {
                return fail("a title view's nested subviews are not supported by this ibtool");
            }
            title_parts.push(sub.clone());
        }
        let constraints: Vec<String> = scene.own_constraints.iter().map(|c| {
            if c.0 == title { Ok(c.1.clone()) } else { fail("a title view's subviews' own constraints are not supported by this ibtool") }
        }).collect::<Result<_, _>>()?;
        title_parts.splice(0..0, constraints);
        values.push(("UITitleView", object));
        bar_items.insert(0, title);
    }
    values.push(("UICenterItemGroups", nib.empty_array()));
    if let Some(entries) = take("UIRightBarButtonItems") {
        values.push(("UIRightBarButtonItems", nib.array("NSArray", entries)));
    }
    let mode = match n.attribute("largeTitleDisplayMode") {
        None | Some("automatic") => 0,
        Some("always") => 1,
        Some("never") => 2,
        Some(other) => return fail(format!("largeTitleDisplayMode {other} is not supported by this ibtool")),
    };
    values.push(("UILargeTitleDisplayMode", Value::Int(mode)));
    // One item's, in its own order (a corpus storyboard); several items'
    // order isn't established.
    if children(n, "barButtonItem").chain(n.children().filter(|l| l.is_element()).flat_map(|l| children(l, "barButtonItem"))).filter(|b| children(*b, "userDefinedRuntimeAttributes").next().is_some()).count() > 1 {
        return fail("runtime attributes of several bar button items are not supported by this ibtool");
    }
    Ok(NavigationItem { value: Value::New(Object::new("UINavigationItem", values).named(name)), bar_items, actions, segues, responder_actions, item_ids, pairs, title_parts })
}

/// A bar button item with a title or a system item, and its actions on the
/// controller (selector, `name`) and its segue (with `name`) pushed to
/// `actions` and `segues`.
#[allow(clippy::too_many_arguments)]
fn bar_button_item<'a, 'i>(
    nib: &mut Nib, b: Node<'a, 'i>, name: &str, vc_id: &str, actions: &mut Vec<(String, String, i64)>, segues: &mut Vec<(Node<'a, 'i>, String)>,
    responder: Option<&str>, responder_actions: &mut Vec<(String, String)>, pairs: Option<&mut Vec<Value>>,
) -> Result<Object, String> {
    only_attributes(b, &[("key", None), ("title", None), ("image", None), ("style", None), ("systemItem", None), ("width", None), ("id", None), ("enabled", Some("NO"))])?;
    // A custom view (a button, a segmented control...) is compiled as a
    // subview, first among the item's values and listed after it among the
    // objects (two probes). Its actions on the controller keep their event
    // masks (two probes); one with subviews, outlets, constraints or a
    // custom class is refused.
    let custom = custom_view(b);
    for c in b.children().filter(|c| c.is_element()) {
        let attributes = c.has_tag_name("userDefinedRuntimeAttributes") && pairs.is_some();
        if !["connections", "color", "inset"].contains(&c.tag_name().name()) && Some(c) != custom && !attributes {
            return fail(format!("<{}> inside <barButtonItem> is not supported by this ibtool", c.tag_name().name()));
        }
    }
    let mut pairs = pairs;
    if let Some(pairs) = &mut pairs {
        pairs.extend(runtime_attributes(nib, b, name)?);
    }
    let mut values = Vec::new();
    if let Some(v) = custom {
        let other = |d: &Node| matches!(d.tag_name().name(), "subviews" | "constraints" | "outlet" | "outletCollection");
        // Of a custom class, swapped in as a subview is (a corpus
        // storyboard's button).
        if v.descendants().any(|d| other(&d)) {
            return fail("a bar button item's custom view with subviews, constraints, outlets or segues is not supported by this ibtool");
        }
        let mut scene = Scene::new(vc_id, None, v, None);
        let object = subview(nib, &mut scene, v)?;
        // Its pairs (a switch's frame) are its navigation item's, where its
        // pairs go (a corpus storyboard); beside the item's own runtime
        // attributes, their order isn't established.
        if !scene.pairs.is_empty() {
            match &mut pairs {
                Some(pairs) if pairs.is_empty() => pairs.extend(std::mem::take(&mut scene.pairs).into_iter().map(|p| p.1)),
                _ => return fail("a bar button item's custom view with runtime attributes here is not supported by this ibtool"),
            }
        }
        if !scene.accessibility.is_empty() || scene.subviews.len() > 1 {
            return fail("a bar button item's custom view with accessibility settings is not supported by this ibtool");
        }
        // A control's segue is templated as an item's is, the control
        // performing it on its own event (a corpus storyboard's button);
        // beside other actions of custom views, their order isn't
        // established.
        for (selector, source, mask, target) in scene.actions {
            if let Some(i) = target.strip_prefix("upstream segue ").and_then(|i| i.parse::<usize>().ok()) {
                let sg = v.descendants().find(|d| d.has_tag_name("segue") && d.attribute("id") == Some(scene.segues[i].as_str())).ok_or("a custom view's segue")?;
                if mask != 64 || sg.attribute("popoverAnchorView").is_some() || actions.iter().any(|a| a.2 != 0) {
                    return fail("a bar button item's custom view's segue beside other actions of custom views is not supported by this ibtool");
                }
                segues.push((sg, source));
                continue;
            }
            if target != "upstream" {
                return fail("a bar button item's custom view's actions on anything but its controller are not supported by this ibtool");
            }
            if segues.iter().any(|s| s.1 != name) && mask != 0 {
                return fail("a bar button item's custom view's segue beside other actions of custom views is not supported by this ibtool");
            }
            actions.push((selector, source, mask));
        }
        values.push(("UICustomView", object));
    }
    if children(b, "color").any(|c| c.attribute("key") != Some("tintColor")) {
        return fail("bar button item colours other than a tint colour are not supported by this ibtool");
    }
    if children(b, "inset").any(|i| i.attribute("key") != Some("imageInsets")) {
        return fail("bar button item insets other than its image insets are not supported by this ibtool");
    }
    for c in children(b, "connections") {
        only_children(c, &["action", "segue"])?;
        if children(c, "segue").count() > 1 || children(c, "action").count() > 1 {
            return fail("a bar button item with more than one action or segue is not supported by this ibtool");
        }
        segues.extend(children(c, "segue").map(|sg| (sg, name.to_string())));
        for a in children(c, "action") {
            only_attributes(a, &[("selector", None), ("destination", None), ("id", None)])?;
            let destination = attr(a, "destination")?;
            let to_responder = responder == Some(destination);
            if destination != vc_id && !to_responder {
                return fail("a bar button item's actions on anything but its controller are not supported by this ibtool");
            }
            // Beside a segue, Xcode drops the action, whatever their order
            // (two probes).
            if children(c, "segue").next().is_none() {
                let selector = attr(a, "selector")?.to_string();
                if to_responder {
                    responder_actions.push((selector, name.to_string()));
                } else {
                    actions.push((selector, name.to_string(), 0));
                }
            }
        }
    }
    // Left out when it isn't (three documents).
    if b.attribute("enabled").is_none() {
        values.push(("UIEnabled", Value::Bool(true)));
    }
    // UIBarButtonSystemItem, as probed.
    if let Some(item) = b.attribute("systemItem") {
        // Xcode archives close as done.
        const ITEMS: [&str; 24] = [
            "done", "cancel", "edit", "save", "add", "flexibleSpace", "fixedSpace", "compose", "reply", "action", "organize", "bookmarks", "search",
            "refresh", "stop", "camera", "trash", "play", "pause", "rewind", "fastForward", "undo", "redo", "pageCurl",
        ];
        let code = match item {
            "close" => 0,
            _ => ITEMS.iter().position(|i| *i == item).ok_or_else(|| format!("bar button system item {item} is not supported by this ibtool"))? as i64,
        };
        values.push(("UIIsSystemItem", Value::Bool(true)));
        values.push(("UISystemItem", Value::Int(code)));
        // A space hides the bar's shared background.
        if code == 5 || code == 6 {
            if b.attribute("style") != Some("plain") {
                return fail("a bar button space with a style is not supported by this ibtool");
            }
            values.push(("UIHidesSharedBG", Value::Bool(true)));
        }
    }
    // No style is the legacy bordered one; plain is left out.
    match b.attribute("style") {
        None => values.push(("UIStyle", Value::Int(1))),
        Some("plain") => {}
        Some("done") => values.push(("UIStyle", Value::Int(2))),
        Some(other) => return fail(format!("bar button style {other} is not supported by this ibtool")),
    }
    // A title, an image or both, after the style; or a system item.
    match (b.attribute("title"), b.attribute("image"), b.attribute("systemItem")) {
        (title, image, None) if title.is_some() || image.is_some() => {
            if let Some(title) = title {
                values.push(("UITitle", nib.text(attr(b, "id")?, "title", title)));
            }
            if let Some(image) = image {
                values.push(("UIImage", nib.image(image)));
            }
        }
        (None, None, _) => {}
        _ => return fail("a bar button item with a system item and a title or an image is not supported by this ibtool"),
    }
    // Its image insets (top, left, bottom, right), before its tint (four
    // probes).
    if let Some(i) = child(b, "inset", "imageInsets") {
        let side = |a: &str| i.attribute(a).map_or(Ok(0.0), number);
        values.push(("UIImageInsets", doubles(&[side("minY")?, side("minX")?, side("maxY")?, side("maxX")?])));
    }
    // Its tint, last (two probes).
    if let Some(c) = child(b, "color", "tintColor") {
        values.push(("UITintColor", color(nib, c)?));
    }
    // A width after its title (a corpus storyboard); beside an image,
    // insets, a tint or a custom view it isn't established.
    if let Some(w) = b.attribute("width") {
        if values.iter().any(|v| matches!(v.0, "UIImage" | "UIImageInsets" | "UITintColor" | "UICustomView")) {
            return fail("a bar button item's width beside an image, insets, a tint or a custom view is not supported by this ibtool");
        }
        values.push(("UIWidth", Value::Float(number(w)? as f32)));
    }
    Ok(Object::new("UIBarButtonItem", values))
}

/// A text style's default point size, as a minimum font size scales it
/// (ten probes).
fn text_style_size(style: &str) -> Result<f64, String> {
    Ok(match style {
        "UICTFontTextStyleBody" | "UICTFontTextStyleHeadline" => 17.0,
        "UICTFontTextStyleCallout" => 16.0,
        "UICTFontTextStyleSubhead" => 15.0,
        "UICTFontTextStyleFootnote" => 13.0,
        "UICTFontTextStyleCaption1" => 12.0,
        "UICTFontTextStyleCaption2" => 11.0,
        "UICTFontTextStyleTitle1" => 28.0,
        "UICTFontTextStyleTitle2" => 22.0,
        "UICTFontTextStyleTitle3" => 20.0,
        other => return fail(format!("a minimum font size with the {other} text style is not supported by this ibtool")),
    })
}

/// A text style's font as Xcode archives it: name, traits and the size
/// recorded for NSFont, per platform.
fn text_style(platform: Platform, style: &str) -> Result<(&'static str, i64, f64), String> {
    Ok(match (platform, style) {
        (Platform::Ios, "UICTFontTextStyleHeadline") => (".SFUI-Semibold", 2, 14.0),
        (Platform::Ios, "UICTFontTextStyleCallout") => (".SFUI-Regular", 0, 13.0),
        (Platform::Ios, "UICTFontTextStyleBody") => (".SFUI-Regular", 0, 14.0),
        (Platform::Ios, "UICTFontTextStyleSubhead") => (".SFUI-Regular", 0, 12.0),
        (Platform::Ios, "UICTFontTextStyleFootnote") => (".SFUI-Regular", 0, 12.0),
        (Platform::Ios, "UICTFontTextStyleCaption1" | "UICTFontTextStyleCaption2") => (".SFUI-Regular", 0, 11.0),
        (Platform::Ios, "UICTFontTextStyleTitle0") => (".SFUI-Regular", 0, 31.0),
        (Platform::Ios, "UICTFontTextStyleTitle1") => (".SFUI-Regular", 0, 25.0),
        (Platform::Ios, "UICTFontTextStyleTitle2") => (".SFUI-Regular", 0, 19.0),
        (Platform::Ios, "UICTFontTextStyleTitle3") => (".SFUI-Regular", 0, 17.0),
        // tvOS's, from one storyboard labelling each: Medium but for
        // Footnote, none bold.
        (Platform::Tvos, "UICTFontTextStyleHeadline") => (".SFUI-Medium", 0, 38.0),
        (Platform::Tvos, "UICTFontTextStyleBody") => (".SFUI-Medium", 0, 29.0),
        (Platform::Tvos, "UICTFontTextStyleCallout") => (".SFUI-Medium", 0, 31.0),
        (Platform::Tvos, "UICTFontTextStyleSubhead") => (".SFUI-Medium", 0, 29.0),
        (Platform::Tvos, "UICTFontTextStyleFootnote") => (".SFUI-Regular", 0, 29.0),
        (Platform::Tvos, "UICTFontTextStyleCaption1") => (".SFUI-Medium", 0, 25.0),
        (Platform::Tvos, "UICTFontTextStyleCaption2") => (".SFUI-Medium", 0, 23.0),
        (Platform::Tvos, "UICTFontTextStyleTitle1") => (".SFUI-Medium", 0, 76.0),
        (Platform::Tvos, "UICTFontTextStyleTitle2") => (".SFUI-Medium", 0, 57.0),
        (Platform::Tvos, "UICTFontTextStyleTitle3") => (".SFUI-Medium", 0, 48.0),
        _ => return fail(format!("the {style} text style is not supported by this ibtool here")),
    })
}

/// A controller's `<extendedEdge key="edgesForExtendedLayout">` as a
/// UIRectEdge (top 1, left 2, bottom 4, right 8), unless it is all of them,
/// the default.
fn extended_edges(vc: Node) -> Result<Option<i64>, String> {
    let Some(e) = child(vc, "extendedEdge", "edgesForExtendedLayout") else { return Ok(None) };
    only_attributes(e, &[("key", None), ("top", Some("YES")), ("left", Some("YES")), ("bottom", Some("YES")), ("right", Some("YES"))])?;
    let mask = [("top", 1), ("left", 2), ("bottom", 4), ("right", 8)].iter().filter(|(k, _)| e.attribute(*k).is_some()).map(|(_, b)| b).sum();
    Ok((mask != 15).then_some(mask))
}

/// A view's `gestureRecognizers` outlet collection to its scene's
/// recognizer, from its `<connections>`.
/// A view's connections: its outlets, to the controller or another view
/// of the nib, and its gesture recognizer outlet collection.
fn view_connections(scene: &mut Scene, n: Node, name: &str) -> Result<(), String> {
    for c in children(n, "connections") {
        only_children(c, &["outlet", "outletCollection", "action"])?;
        for a in children(c, "action") {
            // A control of the document's own class; a plain view with an action no document showed.
            if n.attribute("customClass").is_none() {
                return fail("an action of a view without a class of its own is not supported by this ibtool");
            }
            only_attributes(a, &[("selector", None), ("destination", None), ("eventType", None), ("id", None)])?;
            let Some(target) = action_target(scene, a)? else { continue };
            let mask = match attr(a, "eventType")? {
                "touchUpInside" => 64,
                "valueChanged" => 4096,
                other => return fail(format!("a view's {other} action is not supported by this ibtool")),
            };
            scene.actions.push((attr(a, "selector")?.to_string(), name.to_string(), mask, target.into()));
        }
        for o in children(c, "outlet") {
            only_attributes(o, &[("property", None), ("destination", None), ("id", None)])?;
            let (label, destination) = (attr(o, "property")?.to_string(), attr(o, "destination")?);
            // One to a constraint is as a controller's (one probe).
            let constraint = n.document().descendants().find(|d| d.has_tag_name("constraint") && d.attribute("id") == Some(destination));
            if destination == scene.vc_id {
                scene.control_outlets.push((label, name.to_string(), "upstream".into()));
            } else if let Some(c) = constraint {
                if c.attribute("placeholder").is_some() {
                    return fail("an outlet to a placeholder constraint is not supported by this ibtool");
                }
                scene.view_outlets.push((label, name.to_string(), constraint_name(c)?));
            } else {
                scene.view_outlets.push((label, name.to_string(), view_name(destination)));
            }
        }
        for o in children(c, "outletCollection") {
            // Of other views or constraints, as a controller's (a corpus
            // xib).
            if o.attribute("property") != Some("gestureRecognizers") {
                only_attributes(o, &[("property", None), ("destination", None), ("collectionClass", None), ("id", None)])?;
                let (label, class) = (attr(o, "property")?, o.attribute("collectionClass").unwrap_or("NSArray"));
                if !matches!(class, "NSArray" | "NSMutableArray") {
                    return fail(format!("an outlet collection of class {class} is not supported by this ibtool"));
                }
                let destination = attr(o, "destination")?;
                let destination = match n.document().descendants().find(|d| d.has_tag_name("constraint") && d.attribute("id") == Some(destination)) {
                    Some(c) if c.attribute("placeholder").is_some() => return fail("an outlet collection of a placeholder constraint is not supported by this ibtool"),
                    Some(c) => constraint_name(c)?,
                    None => view_name(destination),
                };
                match scene.view_collections.iter_mut().find(|v| v.0 == label && v.1 == name) {
                    Some(v) if v.2 == class => v.3.push(destination),
                    Some(_) => return fail("an outlet collection of two classes is not supported by this ibtool"),
                    None => scene.view_collections.push((label.to_string(), name.to_string(), class.to_string(), vec![destination])),
                }
                continue;
            }
            only_attributes(o, &[("property", Some("gestureRecognizers")), ("destination", None), ("appends", Some("YES")), ("id", None)])?;
            let destination = attr(o, "destination")?;
            if !scene.gestures.iter().any(|g| g == destination) {
                return fail("an outlet collection to anything but the scene's gesture recognizers is not supported by this ibtool");
            }
            if scene.gesture_views.iter().any(|(_, gs)| gs.iter().any(|g| g == destination)) {
                return fail("a gesture recognizer of two views, or listed twice, is not supported by this ibtool");
            }
            match scene.gesture_views.iter_mut().find(|(v, _)| v == name) {
                Some((_, gs)) => gs.push(destination.to_string()),
                None => scene.gesture_views.push((name.to_string(), vec![destination.to_string()])),
            }
        }
    }
    Ok(())
}

/// Whether a gesture recognizer's delegate is its scene's controller (the
/// only delegate `gesture_recognizer` accepts).
fn gesture_delegate(r: Node) -> bool {
    children(r, "connections").flat_map(|c| children(c, "outlet")).next().is_some()
}

/// The order a nib lists a scene's gesture recognizers in, as indices into
/// `recognizers` (in document order): by class name (UIKit's, long press,
/// pan, swipe, tap), each class's in reverse document order (eleven probes
/// of two to six recognizers of up to four classes, and a corpus
/// storyboard). Custom classes beside other classes are refused.
fn gesture_listing(recognizers: &[Node]) -> Result<Vec<usize>, String> {
    let class = |r: Node| match r.tag_name().name() {
        "pongPressGestureRecognizer" => "UILongPressGestureRecognizer",
        "panGestureRecognizer" => "UIPanGestureRecognizer",
        "swipeGestureRecognizer" => "UISwipeGestureRecognizer",
        _ => "UITapGestureRecognizer",
    };
    let mut order: Vec<usize> = (0..recognizers.len()).rev().collect();
    order.sort_by_key(|i| class(recognizers[*i]));
    let classes: std::collections::BTreeSet<&str> = recognizers.iter().map(|r| class(*r)).collect();
    if classes.len() > 1 && recognizers.iter().any(|r| r.attribute("customClass").is_some()) {
        return fail("gesture recognizers of a custom class beside other classes are not supported by this ibtool");
    }
    Ok(order)
}

/// The scene's gesture recognizers in their placeholders' order: the views
/// that have them from the last in the document, each view's in its order
/// (seven probes).
fn gesture_order(views: &[(String, Vec<String>)]) -> Vec<&String> {
    views.iter().rev().flat_map(|(_, gs)| gs).collect()
}

/// A scene's gesture recognizer (tap, pan or swipe), with the selectors of
/// its actions on the controller.
fn gesture_recognizer(nib: &mut Nib, module: Option<&str>, r: Node, vc_id: &str) -> Result<(Object, Vec<String>), String> {
    let count = |key: &str| -> Result<Option<i64>, String> {
        match r.attribute(key) {
            None | Some("1") => Ok(None),
            Some(v) => v.parse().map(Some).map_err(|_| format!("{key}=\"{v}\" is not supported by this ibtool")),
        }
    };
    let mut values = Vec::new();
    // Disabled, first (a probe of each kind), and delaying touches'
    // beginning (a corpus storyboard); both together aren't established.
    if r.attribute("enabled").is_some() {
        if r.attribute("delaysTouchesBegan").is_some() {
            return fail("a disabled gesture recognizer delaying touches is not supported by this ibtool");
        }
        values.push(("UIGestureRecognizer.disabled", Value::Bool(true)));
    }
    if r.attribute("delaysTouchesBegan").is_some() {
        values.push(("UIGestureRecognizer.delaysTouchesBegan", Value::Bool(true)));
    }
    // On tvOS none of the touch types (six probes of a tap recognizer).
    let tvos = nib.platform == Platform::Tvos;
    if tvos && (!r.has_tag_name("tapGestureRecognizer") || r.attributes().any(|a| a.name() != "id")) {
        return fail("a tvOS gesture recognizer other than a plain tap one is not supported by this ibtool");
    }
    values.extend([("UIGestureRecognizer.allowedTouchTypes", Value::Int(if tvos { 0 } else { 15 })), ("UIGestureRecognizer.requiresExclusiveTouchType", Value::Bool(true))]);
    let class = match r.tag_name().name() {
        "tapGestureRecognizer" => {
            only_attributes(r, &[("enabled", Some("NO")), ("delaysTouchesBegan", Some("YES")), ("numberOfTapsRequired", None), ("numberOfTouchesRequired", None), ("id", None), ("customClass", None), ("customModule", None), ("customModuleProvider", None)])?;
            let (taps, touches) = (count("numberOfTapsRequired")?, count("numberOfTouchesRequired")?);
            if taps.is_some() && touches.is_some() {
                return fail("a tap gesture recognizer with both its taps and touches set is not supported by this ibtool");
            }
            let mut imp = Vec::new();
            if let Some(t) = taps {
                imp.push(("UITapRecognizer.numberOfTapsRequired", Value::Int(t)));
            }
            if let Some(t) = touches {
                imp.push(("UITapRecognizer.numberOfTouchesRequired", Value::Int(t)));
            }
            values.push(("UITapGestureRecognizer._imp", Value::New(Object::new("UITapRecognizer", imp))));
            "UITapGestureRecognizer"
        }
        // Interface Builder's long press (its element misspelled): a tap
        // recognizer of its taps (0 unless given) and touches, then its
        // touches, minimum duration and allowable movement unless 1, 0.5
        // and 10 (three probes and a corpus storyboard).
        "pongPressGestureRecognizer" => {
            only_attributes(r, &[
                ("enabled", Some("NO")), ("delaysTouchesBegan", Some("YES")), ("allowableMovement", None), ("minimumPressDuration", None),
                ("numberOfTapsRequired", None), ("numberOfTouchesRequired", None), ("id", None), ("customClass", None), ("customModule", None), ("customModuleProvider", None),
            ])?;
            let taps = r.attribute("numberOfTapsRequired").map_or(Ok(0), str::parse::<i64>).map_err(|_| "a long press's taps aren't a number")?;
            let touches = count("numberOfTouchesRequired")?;
            let mut imp = Vec::new();
            if taps != 1 {
                imp.push(("UITapRecognizer.numberOfTapsRequired", Value::Int(taps)));
            }
            if let Some(t) = touches {
                imp.push(("UITapRecognizer.numberOfTouchesRequired", Value::Int(t)));
            }
            values.push(("UILongPressGestureRecognizer._imp", Value::New(Object::new("UITapRecognizer", imp))));
            if let Some(t) = touches {
                values.push(("UILongPressGestureRecognizer.numberOfTouchesRequired", Value::Int(t)));
            }
            let duration = number(r.attribute("minimumPressDuration").unwrap_or("0.5"))?;
            if duration != 0.5 {
                values.push(("UILongPressGestureRecognizer.minimumPressDuration", Value::Float(duration as f32)));
            }
            let movement = number(r.attribute("allowableMovement").unwrap_or("10"))?;
            if movement != 10.0 {
                values.push(("UILongPressGestureRecognizer.allowableMovement", Value::Float(movement as f32)));
            }
            "UILongPressGestureRecognizer"
        }
        "panGestureRecognizer" => {
            only_attributes(r, &[("enabled", Some("NO")), ("delaysTouchesBegan", Some("YES")), ("minimumNumberOfTouches", None), ("maximumNumberOfTouches", None), ("id", None), ("customClass", None), ("customModule", None), ("customModuleProvider", None)])?;
            if let Some(t) = count("minimumNumberOfTouches")? {
                values.push(("UIPanGestureRecognizer.minimumNumberOfTouches", Value::Int(t)));
            }
            if let Some(t) = r.attribute("maximumNumberOfTouches") {
                let t = t.parse().map_err(|_| format!("maximumNumberOfTouches=\"{t}\" is not supported by this ibtool"))?;
                values.push(("UIPanGestureRecognizer.maximumNumberOfTouches", Value::Int(t)));
            }
            values.push(("UIPanGestureRecognizer.allowedScrollTypesMask", Value::Int(0)));
            "UIPanGestureRecognizer"
        }
        "swipeGestureRecognizer" => {
            only_attributes(r, &[("enabled", Some("NO")), ("delaysTouchesBegan", Some("YES")), ("direction", None), ("id", None), ("customClass", None), ("customModule", None), ("customModuleProvider", None)])?;
            // UISwipeGestureRecognizerDirection; right, the default, is
            // left out.
            match r.attribute("direction") {
                None | Some("right") => {}
                Some("left") => values.push(("UISwipeGestureRecognizer.direction", Value::Int(2))),
                Some("up") => values.push(("UISwipeGestureRecognizer.direction", Value::Int(4))),
                Some("down") => values.push(("UISwipeGestureRecognizer.direction", Value::Int(8))),
                Some(other) => return fail(format!("swipe direction {other} is not supported by this ibtool")),
            }
            "UISwipeGestureRecognizer"
        }
        other => return fail(format!("<{other}> is not supported by this ibtool")),
    };
    let mut selectors = Vec::new();
    for c in children(r, "connections") {
        // A segue, the caller's (see `gesture_segue`).
        only_children(c, &["action", "outlet", "segue"])?;
        if children(c, "segue").count() > 1 || (children(c, "segue").next().is_some() && children(c, "action").next().is_some()) {
            return fail("a gesture recognizer with several segues, or a segue and an action, is not supported by this ibtool");
        }
        // Its delegate, the scene's controller: see `gesture_delegate`.
        for o in children(c, "outlet") {
            only_attributes(o, &[("property", Some("delegate")), ("destination", Some(vc_id)), ("id", None)])?;
        }
        for a in children(c, "action") {
            only_attributes(a, &[("selector", None), ("destination", None), ("id", None)])?;
            if attr(a, "destination")? != vc_id {
                return fail("a gesture recognizer's actions on anything but the scene's view controller are not supported by this ibtool");
            }
            selectors.push(attr(a, "selector")?.to_string());
        }
    }
    if selectors.len() > 1 {
        return fail("a gesture recognizer with more than one action is not supported by this ibtool");
    }
    // A custom class is swapped in for it, as for a view (two probes).
    if r.attribute("customClass").is_some() {
        let runtime = runtime_class_name(r, module, class)?;
        values.push(("UIClassName", nib.string(&runtime)));
        values.push(("UIOriginalClassName", nib.string(class)));
        return Ok((Object::new("UIClassSwapper", values), selectors));
    }
    Ok((Object::new(class, values), selectors))
}

/// A view's `contentMode`: UIViewContentMode (scaleToFill, 0, is left out).
fn content_mode(name: &str) -> Result<i64, String> {
    const MODES: [&str; 13] =
        ["scaleToFill", "scaleAspectFit", "scaleAspectFill", "redraw", "center", "top", "bottom", "left", "right", "", "topRight", "bottomLeft", "bottomRight"];
    // Xcode compiles topLeft as scaleToFill: refused. Older documents'
    // `TopLeft` is UIViewContentModeTopLeft, 9 (one probe).
    if name == "TopLeft" {
        return Ok(9);
    }
    MODES.iter().position(|m| !m.is_empty() && *m == name).map(|p| p as i64).ok_or_else(|| format!("contentMode=\"{name}\" is not supported by this ibtool"))
}

/// A system colour by name, as the table above has it.
fn system_color_named(nib: &mut Nib, name: &str) -> Result<Value, String> {
    let (_, c) = SYSTEM_COLORS.iter().find(|(n, _)| *n == name).ok_or_else(|| format!("system colour {name} is not supported by this ibtool"))?;
    nib.system_color(name, c)
}

/// A text field's or text view's `<textInputTraits>` as its values, in Xcode's order. The
/// enumerations are UIKit's; a default (0) is left out. Secure entry turns
/// autocorrection and inline prediction off.
fn text_input_traits(nib: &mut Nib, t: Node, text_view: bool) -> Result<Vec<(&'static str, Value)>, String> {
    only_attributes(t, &[
        ("key", Some("textInputTraits")), ("autocapitalizationType", None), ("autocorrectionType", None), ("spellCheckingType", None),
        ("keyboardType", None), ("keyboardAppearance", None), ("returnKeyType", None), ("enablesReturnKeyAutomatically", Some("YES")),
        ("secureTextEntry", Some("YES")), ("textContentType", None), ("smartDashesType", None), ("smartInsertDeleteType", None),
        ("smartQuotesType", None),
    ])?;
    if t.has_children() {
        return fail("text input traits with children are not supported by this ibtool");
    }
    let lookup = |key: &str, names: &[&str]| -> Result<i64, String> {
        match t.attribute(key) {
            None => Ok(0),
            Some(v) => names.iter().position(|n| *n == v).map(|i| i as i64).ok_or_else(|| format!("{key}=\"{v}\" is not supported by this ibtool")),
        }
    };
    let no_yes = ["default", "no", "yes"];
    let secure = t.attribute("secureTextEntry").is_some();
    let mut values = Vec::new();
    // A text view's default is sentences: it leaves that out and writes
    // none.
    let capitalization = lookup("autocapitalizationType", &["none", "words", "sentences", "allCharacters"])?;
    if (text_view && capitalization != 2) || (!text_view && capitalization != 0) {
        values.push(("UIAutocapitalizationType", Value::Int(capitalization)));
    }
    let mut push = |key: &'static str, v: i64| {
        if v != 0 {
            values.push((key, Value::Int(v)));
        }
    };
    push("UIAutocorrectionType", if secure { 1 } else { lookup("autocorrectionType", &no_yes)? });
    push("UISpellCheckingType", lookup("spellCheckingType", &no_yes)?);
    push("UIKeyboardAppearance", match t.attribute("keyboardAppearance") {
        Some("alert") => 1,
        _ => lookup("keyboardAppearance", &["default", "dark", "light"])?,
    });
    push("UIKeyboardType", lookup("keyboardType", &[
        "default", "alphabet", "numbersAndPunctuation", "URL", "numberPad", "phonePad", "namePhonePad", "emailAddress", "decimalPad", "twitter",
        "webSearch",
    ])?);
    push("UIReturnKeyType", lookup("returnKeyType", &[
        "default", "go", "google", "join", "next", "route", "search", "send", "yahoo", "done", "emergencyCall", "continue",
    ])?);
    if t.attribute("enablesReturnKeyAutomatically").is_some() {
        values.push(("UIEnablesReturnKeyAutomatically", Value::Bool(true)));
    }
    if secure {
        values.push(("UISecureTextEntry", Value::Bool(true)));
    }
    if let Some(content) = t.attribute("textContentType") {
        values.push(("UITextContentType", nib.string(content)));
    }
    let mut push = |key: &'static str, v: i64| {
        if v != 0 {
            values.push((key, Value::Int(v)));
        }
    };
    push("UITextSmartInsertDeleteType", lookup("smartInsertDeleteType", &no_yes)?);
    push("UITextSmartQuotesType", lookup("smartQuotesType", &no_yes)?);
    push("UITextSmartDashesType", lookup("smartDashesType", &no_yes)?);
    if secure {
        values.push(("UITextInlinePredictionType", Value::Int(1)));
    }
    Ok(values)
}

/// The class a custom class names at run time: a Swift class in a module is
/// named as the Swift runtime names it (`_TtC`, then the module and class,
/// each after its length in bytes; the standard library is `s`). A module
/// the target provides is ibtool's `--module`, when there is one.
pub(crate) fn runtime_class_name(n: Node, module: Option<&str>, default: &str) -> Result<String, String> {
    let Some(class) = n.attribute("customClass") else {
        if n.attribute("customModule").is_some() || n.attribute("customModuleProvider").is_some_and(|p| !p.is_empty()) {
            return fail("a custom module without a custom class is not supported by this ibtool");
        }
        return Ok(default.into());
    };
    let module = match (n.attribute("customModuleProvider"), module) {
        // Any provider but none is the target's (an unexpanded template
        // variable among them: 20 corpus templates).
        (Some(p), Some(m)) if !p.is_empty() => Some(m),
        _ => n.attribute("customModule"),
    };
    Ok(match module {
        None | Some("") => class.to_string(),
        Some("Swift") => format!("_TtCs{}{class}", class.len()),
        Some(m) if m.starts_with("__") => return fail(format!("custom module {m} is not supported by this ibtool")),
        Some(m) => format!("_TtC{}{m}{}{class}", m.len(), class.len()),
    })
}

/// A system font's named size (`<fontDescription size=…>`): the button
/// size 18 (one probe), the system size 14 (a corpus xib).
fn named_font_size(name: &str) -> Result<f64, String> {
    match name {
        "button" => Ok(18.0),
        "system" => Ok(14.0),
        other => fail(format!("size=\"{other}\" on <fontDescription> is not supported by this ibtool")),
    }
}

/// A label's minimum font size and scale factor, when it adjusts its font
/// size to fit (the default) and has either. A scale factor's size is
/// rounded to the nearest quarter point, halves up; a size's factor is the
/// size over the font's: the archived font's (`description`), a size
/// class's where the device has it (a pre-iOS 8 xib's runtime nib).
fn minimum_font_size(n: Node, description: Option<Node>) -> Result<Option<(f32, f32)>, String> {
    if n.attribute("adjustsFontSizeToFit").is_some() {
        return Ok(None);
    }
    let (factor, size) = (n.attribute("minimumScaleFactor"), n.attribute("minimumFontSize"));
    if factor.is_none() && size.map_or(true, |s| number(s) == Ok(0.0)) {
        return Ok(None);
    }
    // A text style's size is its default Dynamic Type size.
    let font_size = match (description.and_then(|f| f.attribute("pointSize")), description.and_then(|f| f.attribute("style")), description.and_then(|f| f.attribute("size"))) {
        (Some(size), _, _) => number(size)?,
        (None, Some(style), _) => text_style_size(style)?,
        (None, None, Some(named)) => named_font_size(named)?,
        (None, None, None) => return fail("a minimum font size without the font's point size is not supported by this ibtool"),
    };
    Ok(Some(match (factor, size) {
        (Some(factor), _) => {
            let factor = number(factor)? as f32;
            (((factor as f64 * font_size * 4.0).round() / 4.0) as f32, factor)
        }
        (None, Some(size)) => {
            let size = number(size)? as f32;
            (size, (size as f64 / font_size) as f32)
        }
        (None, None) => unreachable!(),
    }))
}

/// A font: `<fontDescription>`, or a control's default system font. Equal
/// fonts are one object.
fn font(nib: &mut Nib, n: Option<Node>, default_size: Option<f64>) -> Result<Value, String> {
    let (style, name, size, face) = match n {
        Some(n) => {
            if let Some(style) = n.attribute("style") {
                only_attributes(n, &[("key", None), ("style", None)])?;
                (Some(style), None, 0.0, "regular")
            } else if let Some(name) = n.attribute("name") {
                only_attributes(n, &[("key", None), ("name", None), ("family", None), ("pointSize", None)])?;
                (None, Some(name), number(attr(n, "pointSize")?)?, "regular")
            } else {
                only_attributes(n, &[("key", None), ("type", None), ("weight", None), ("pointSize", None), ("size", None)])?;
                // The bold system font is the bold weight.
                let face = match (attr(n, "type")?, n.attribute("weight")) {
                    ("system", weight) => weight.unwrap_or("regular"),
                    ("boldSystem", None) => "bold",
                    ("italicSystem", None) => "italic",
                    (kind, _) => return fail(format!("a {kind} font with a weight is not supported by this ibtool")),
                };
                // No size is 12 points (two probes); a named size is its own.
                let point_size = match (n.attribute("size"), n.attribute("pointSize")) {
                    (Some(named), None) => named_font_size(named)?,
                    (None, _) => number(attr(n, "pointSize")?)?,
                    (Some(_), Some(_)) => return fail("a font with both a size and a point size is not supported by this ibtool"),
                };
                let size = match (point_size, face) {
                    (0.0, "regular" | "bold") => 12.0,
                    (0.0, _) => return fail(format!("a {face} system font without a size is not supported by this ibtool")),
                    (size, _) => size,
                };
                (None, None, size, face)
            }
        }
        None => (None, None, default_size.ok_or("a font is required")?, "regular"),
    };
    // The system font's own name is the regular system font (one of the
    // corpus's).
    let name = name.filter(|n| *n != ".AppleSystemUIFont");
    // Xcode archives a font it finds under its own name.
    let name = name.map(|name| fonts::ALIASES.iter().find(|(a, _)| *a == name).map_or(name, |(_, to)| to));
    let key = format!("font:{style:?}:{name:?}:{size}:{face}");
    if let Some(v) = nib.existing(&key) {
        return Ok(v);
    }
    let mut values = Vec::new();
    let mut scaling = true;
    let (font_name, traits, ns_size, system) = match (style, name) {
        (Some(style), _) => {
            let (name, traits, ns_size) = text_style(nib.platform, style)?;
            let name_value = nib.string(name);
            values.push(("UIFontName", name_value));
            values.push(("UIIBTextStyle", nib.string(style)));
            (name, traits, ns_size, true)
        }
        (None, Some(name)) => {
            // One Xcode doesn't find is archived differently (see ibtool.md):
            // without the scaling keys, with options 0. One
            // installed on the Mac or in a simulator that Xcode still doesn't
            // find (Courier) is archived some other way, as are the
            // system's own hidden names (`.AppleSystemUIFont`): refused.
            let found = fonts::FONTS.binary_search_by(|(n, _)| n.cmp(&name)).ok().map(|i| fonts::FONTS[i].1);
            if found.is_none() && (name.starts_with('.') || fonts::installed(name)) {
                return fail(format!("font {name} is not one Xcode's ibtool finds for iOS, which is not supported by this ibtool"));
            }
            values.push(("UIFontName", nib.string(name)));
            let name_key = nib.string("NSFontNameAttribute");
            let name_value = nib.string(name);
            let size_key = nib.string("NSFontSizeAttribute");
            let size_value = nib.double_number(size);
            let attributes = nib.array("NSDictionary", vec![name_key, name_value, size_key, size_value]);
            values.push(("UIFontDescriptor", Value::New(Object::new("UIFontDescriptor", vec![
                ("UIFontDescriptorAttributes", attributes),
                ("UIFontDescriptorOptions", Value::Int(if found.is_some() { 0x8000_0000 } else { 0 })),
            ]))));
            scaling = found.is_some();
            (name, found.unwrap_or(0), size, false)
        }
        (None, None) => {
            // The system font's faces: its name, CoreText usage and traits.
            let (name, usage, traits) = match face {
                "ultraLight" => (".SFUI-Ultralight", "CTFontUltraLightUsage", 16),
                "thin" => (".SFUI-Thin", "CTFontThinUsage", 4),
                "light" => (".SFUI-Light", "CTFontLightUsage", 8),
                "regular" => (".SFUI-Regular", "CTFontRegularUsage", 0),
                "medium" => (".SFUI-Medium", "CTFontMediumUsage", 0),
                "semibold" => (".SFUI-Semibold", "CTFontDemiUsage", 2),
                "bold" => (".SFUI-Bold", "CTFontEmphasizedUsage", 2),
                "heavy" => (".SFUI-Heavy", "CTFontHeavyUsage", 2),
                "black" => (".SFUI-Black", "CTFontBlackUsage", 2),
                "italic" => (".SFUI-RegularItalic", "CTFontObliqueUsage", 1),
                other => return fail(format!("system font weight {other} is not supported by this ibtool")),
            };
            values.push(("UIFontName", nib.string(name)));
            let mut attributes = Vec::new();
            // Italic is a symbolic trait too.
            if face == "italic" {
                let traits_key = nib.string("NSCTFontTraitsAttribute");
                let symbolic_key = nib.string("NSCTFontSymbolicTrait");
                let symbolic = nib.int_number(1);
                attributes.extend([traits_key, nib.array("NSDictionary", vec![symbolic_key, symbolic])]);
            }
            attributes.extend([nib.string("NSCTFontUIUsageAttribute"), nib.string(usage)]);
            // Bold overrides the emphasized usage, in a mutable dictionary.
            if face == "bold" {
                attributes.extend([nib.string("NSCTFontUIUsageOverrideAttribute"), nib.string("CTFontBoldUsage")]);
            }
            let size_key = nib.string("NSFontSizeAttribute");
            let size_value = nib.double_number(size);
            attributes.extend([size_key, size_value]);
            let class = if face == "bold" { "NSMutableDictionary" } else { "NSDictionary" };
            let attributes = nib.array(class, attributes);
            values.push(("UIFontDescriptor", Value::New(Object::new("UIFontDescriptor", vec![
                ("UIFontDescriptorAttributes", attributes),
                ("UIFontDescriptorOptions", Value::Int(2147517444)),
            ]))));
            (name, traits, size, true)
        }
    };
    values.push(("UIFontPointSize", Value::Double(size)));
    if scaling {
        values.push(("UIFontTextStyleForScaling", Value::Nil));
        values.push(("UIFontPointSizeForScaling", Value::Double(0.0)));
        values.push(("UIFontMaximumPointSizeAfterScaling", Value::Double(0.0)));
    }
    values.push(("UIFontTraits", Value::Int(traits)));
    values.push(("UISystemFont", Value::Bool(system)));
    values.push(("NSName", nib.string(font_name)));
    values.push(("NSSize", Value::Double(ns_size)));
    Ok(nib.shared(key, || Object::new("UIFont", values).with_fallback("NSFont")))
}

/// A tvOS button's default font, whatever its type: the Body text style,
/// at its size category (3), not as a label's text style (four probes and
/// a corpus storyboard).
fn tvos_button_font(nib: &mut Nib) -> Value {
    if let Some(v) = nib.existing("font:tvOS button") {
        return v;
    }
    let name = nib.string(".SFUI-Medium");
    let attributes = vec![
        nib.string("NSCTFontSizeCategoryAttribute"),
        nib.int_number(3),
        nib.string("NSCTFontUIUsageAttribute"),
        nib.string("UICTFontTextStyleBody"),
        nib.string("NSFontSizeAttribute"),
        nib.double_number(29.0),
    ];
    let attributes = nib.array("NSDictionary", attributes);
    let descriptor = Value::New(Object::new("UIFontDescriptor", vec![("UIFontDescriptorAttributes", attributes), ("UIFontDescriptorOptions", Value::Int(2147517444))]));
    let ns_name = nib.string(".SFUI-Medium");
    let values = vec![
        ("UIFontName", name),
        ("UIFontDescriptor", descriptor),
        ("UIFontPointSize", Value::Double(29.0)),
        ("UIFontTextStyleForScaling", Value::Nil),
        ("UIFontPointSizeForScaling", Value::Double(0.0)),
        ("UIFontMaximumPointSizeAfterScaling", Value::Double(0.0)),
        ("UIFontTraits", Value::Int(0)),
        ("UISystemFont", Value::Bool(true)),
        ("NSName", ns_name),
        ("NSSize", Value::Double(29.0)),
    ];
    nib.shared("font:tvOS button".into(), || Object::new("UIFont", values).with_fallback("NSFont"))
}

#[derive(Clone, Copy)]
struct Frame {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

thread_local! {
    /// The frames Xcode lays views out at where they differ from the
    /// document's (`autoresize`), by document and node, for the root view
    /// being compiled.
    static LAID_OUT: std::cell::RefCell<HashMap<(usize, roxmltree::NodeId), Frame>> = std::cell::RefCell::new(HashMap::new());
}

fn laid_out_key(n: Node) -> (usize, roxmltree::NodeId) {
    (n.document() as *const Document as usize, n.id())
}

/// Lays out the subviews of `view`, resized from `old` to `new` (width,
/// height), by their autoresizing masks as Xcode does below iOS 17 (49
/// probed subviews at iOS 16): along each axis a single flexible part
/// takes the whole change (a size no less than 0); several share it in
/// proportion to their lengths; then both edges are rounded down, unless
/// neither moved. Several flexible parts one of which is empty, or that
/// the change leaves less than nothing, are refused (Xcode does
/// otherwise), as is a resized subview's own subviews' layout. `skip`
/// keeps a subview's frame.
fn autoresize(view: Node, old: (f64, f64), new: (f64, f64), skip: &dyn Fn(Node) -> bool) -> Result<(), String> {
    fn axis(origin: f64, size: f64, old: f64, new: f64, flexible: [bool; 3]) -> Result<(f64, f64), String> {
        let change = new - old;
        let parts = [origin, size, old - origin - size];
        let (left, right) = match flexible {
            [false, false, _] => return Ok((origin, size)),
            [true, false, false] => (origin + change, origin + change + size),
            [false, true, false] => (origin, origin + (size + change).max(0.0)),
            _ => {
                let total: f64 = (0..3).filter(|i| flexible[*i]).map(|i| parts[i]).sum();
                if (0..3).any(|i| flexible[i] && parts[i] == 0.0) || total + change < 0.0 {
                    return fail("an autoresizing subview with an empty flexible part, or one its superview's resizing leaves less than nothing, is not supported by this ibtool");
                }
                let scale = (total + change) / total;
                let left = if flexible[0] { origin * scale } else { origin };
                (left, left + if flexible[1] { size * scale } else { size })
            }
        };
        let (left, right) = (left.floor(), right.floor());
        Ok((left, right - left))
    }
    for s in children(view, "subviews").flat_map(|s| s.children().filter(|c| c.is_element())) {
        if skip(s) {
            continue;
        }
        let mask = match children(s, "autoresizingMask").next() {
            Some(m) => autoresizing_mask(m)?,
            None => 36,
        };
        // Only a flexible leading margin or size moves it.
        if mask & (1 | 2 | 8 | 16) == 0 {
            continue;
        }
        let f = frame(s)?;
        let flexible = |bits: [i64; 3]| bits.map(|b| mask & b != 0);
        let (x, w) = axis(f.x, f.w, old.0, new.0, flexible([1, 2, 4]))?;
        let (y, h) = axis(f.y, f.h, old.1, new.1, flexible([8, 16, 32]))?;
        if (x, y, w, h) == (f.x, f.y, f.w, f.h) {
            continue;
        }
        let nested = children(s, "subviews").flat_map(|v| v.descendants()).any(|d| d.has_tag_name("autoresizingMask") && autoresizing_mask(d).is_ok_and(|m| m & (1 | 2 | 8 | 16) != 0));
        if (w, h) != (f.w, f.h) && nested {
            return fail("a resized autoresizing subview's own autoresizing subviews are not supported by this ibtool");
        }
        LAID_OUT.with(|m| m.borrow_mut().insert(laid_out_key(s), Frame { x, y, w, h }));
    }
    Ok(())
}

fn frame(n: Node) -> Result<Frame, String> {
    if let Some(f) = LAID_OUT.with(|m| m.borrow().get(&laid_out_key(n)).copied()) {
        return Ok(f);
    }
    let r = frame_node(n).ok_or_else(|| format!("<{}> without a frame", n.tag_name().name()))?;
    // A table's header view is at the table's origin and as wide as the
    // table, whatever its frame or frame inset says (six probes: offsets,
    // other widths, `maxX` insets; a corpus storyboard's). A footer's isn't.
    if n.attribute("key") == Some("tableHeaderView") {
        if let Some(table) = n.parent().filter(|p| p.has_tag_name("tableView")) {
            let h = if r.has_tag_name("frame") {
                only_attributes(r, &[("key", Some("frameInset")), ("minX", None), ("minY", None), ("maxX", None), ("height", None)])?;
                number(attr(r, "height")?)?
            } else {
                number(attr(r, "height")?)?
            };
            return Ok(Frame { x: 0.0, y: 0.0, w: frame(table)?.w, h });
        }
    }
    if r.has_tag_name("frame") {
        only_attributes(r, &[("key", Some("frameInset")), ("minX", None), ("minY", None), ("width", None), ("height", None)])?;
        let (w, h) = (number(attr(r, "width")?)?, number(attr(r, "height")?)?);
        // A percentage is that share of the room its superview leaves it
        // (a corpus storyboard's `minX="50.00%" minY="50.12%"`).
        let superview = || n.parent().filter(|p| p.has_tag_name("subviews")).and_then(|p| p.parent()).ok_or("a frame in percentages without a superview".to_string());
        let min = |key: &str, size: f64, along: fn(&Frame) -> f64| -> Result<f64, String> {
            match r.attribute(key) {
                None => Ok(0.0),
                Some(v) => match v.strip_suffix('%') {
                    Some(pct) => Ok((along(&frame(superview()?)?) - size) * (number(pct)? / 100.0)),
                    None => number(v),
                },
            }
        };
        return Ok(Frame { x: min("minX", w, |f| f.w)?, y: min("minY", h, |f| f.h)?, w, h });
    }
    Ok(Frame { x: number(attr(r, "x")?)?, y: number(attr(r, "y")?)?, w: number(attr(r, "width")?)?, h: number(attr(r, "height")?)? })
}

/// A view's frame: its `<rect key="frame">`, or in older documents a
/// `<frame key="frameInset">`, which with only its minimum edges and size
/// is the frame at those edges (a probe; inset from the other edges it is
/// refused, by `frame`).
fn frame_node<'a, 'i>(n: Node<'a, 'i>) -> Option<Node<'a, 'i>> {
    child(n, "rect", "frame").or_else(|| child(n, "frame", "frameInset"))
}

/// The frame Xcode gives a view without one (or with an all-zero one): 1000x1000
/// at the origin in a document from Interface Builder's toolsVersion 11019
/// on, none before (nine probes, by toolsVersion).
fn missing_frame(n: Node) -> Result<Frame, String> {
    let tools = n.document().root_element().attribute("toolsVersion").and_then(|v| v.parse::<f64>().ok());
    match tools {
        Some(v) if v >= 11019.0 => Ok(Frame { x: 0.0, y: 0.0, w: 1000.0, h: 1000.0 }),
        Some(_) => Ok(Frame { x: 0.0, y: 0.0, w: 0.0, h: 0.0 }),
        None => fail(format!("<{}> without a frame in a document without a toolsVersion", n.tag_name().name())),
    }
}

/// A subview's frame. Without one, or with an all-zero one, a label, button,
/// image view, segmented control or plain view has the missing frame (see
/// `missing_frame`), or has no size if its frame is fixed (image views and
/// segmented controls: four probes).
fn subview_frame(n: Node) -> Result<Frame, String> {
    if let Some(f) = frame_node(n).map(|_| frame(n)).transpose()? {
        if f.x != 0.0 || f.y != 0.0 || f.w != 0.0 || f.h != 0.0 {
            return Ok(f);
        }
    }
    match n.tag_name().name() {
        "label" | "view" | "button" | "imageView" | "segmentedControl" if n.attribute("fixedFrame").is_some() => Ok(Frame { x: 0.0, y: 0.0, w: 0.0, h: 0.0 }),
        "label" | "view" | "button" | "imageView" | "segmentedControl" => missing_frame(n),
        // So is a table view's or navigation bar's (two probes).
        "tableView" | "navigationBar" if n.attribute("fixedFrame").is_none() => missing_frame(n),
        // And a stack view's or page control's (corpus storyboards).
        "stackView" | "pageControl" if n.attribute("fixedFrame").is_none() => missing_frame(n),
        other => fail(format!("<{other}> without a frame")),
    }
}

/// An object's user-defined runtime attributes (`name` the object's), as
/// key-value pairs set when the nib loads: numbers, booleans (as 0 or 1),
/// strings, colours and sizes.
fn runtime_attributes(nib: &mut Nib, n: Node, name: &str) -> Result<Vec<Value>, String> {
    let mut pairs = Vec::new();
    for list in children(n, "userDefinedRuntimeAttributes") {
        only_children(list, &["userDefinedRuntimeAttribute"])?;
        for a in children(list, "userDefinedRuntimeAttribute") {
            let key_path = attr(a, "keyPath")?;
            let value = match attr(a, "type")? {
                "number" => {
                    only_attributes(a, &[("type", None), ("keyPath", None)])?;
                    match (child(a, "integer", "value"), child(a, "real", "value")) {
                        (Some(i), None) => {
                            let v = attr(i, "value")?;
                            nib.int_number(v.parse().map_err(|_| format!("not a number: {v}"))?)
                        }
                        (None, Some(r)) => nib.double_number(number(attr(r, "value")?)?),
                        _ => return fail("a runtime attribute's number without one integer or real is not supported by this ibtool"),
                    }
                }
                "boolean" => {
                    only_attributes(a, &[("type", None), ("keyPath", None), ("value", None)])?;
                    match attr(a, "value")? {
                        "YES" => nib.int_number(1),
                        "NO" => nib.int_number(0),
                        other => return fail(format!("a runtime attribute's boolean {other} is not supported by this ibtool")),
                    }
                }
                "string" => {
                    only_attributes(a, &[("type", None), ("keyPath", None), ("value", None)])?;
                    nib.string(attr(a, "value")?)
                }
                // An image by name, as a view's image is, whether or not
                // the document declares it (two probes).
                "image" => {
                    only_attributes(a, &[("type", None), ("keyPath", None), ("value", None)])?;
                    nib.image(attr(a, "value")?)
                }
                "color" => {
                    only_attributes(a, &[("type", None), ("keyPath", None)])?;
                    color(nib, child(a, "color", "value").ok_or("a runtime attribute's colour without a value")?)?
                }
                "size" => {
                    only_attributes(a, &[("type", None), ("keyPath", None)])?;
                    let s = child(a, "size", "value").ok_or("a runtime attribute's size without a value")?;
                    // The zero size is one object wherever it is used, as
                    // UIKit's is (a corpus storyboard and a probe); any other
                    // is one each (one probe).
                    let text = format!("{{{}, {}}}", number(attr(s, "width")?)?, number(attr(s, "height")?)?);
                    let make = |nib: &mut Nib| {
                        let size = nib.string(&text);
                        Object::new("NSValue", vec![("NS.special", Value::Int(2)), ("NS.sizeval", size)])
                    };
                    if text != "{0, 0}" {
                        Value::New(make(nib))
                    } else if let Some(v) = nib.existing("size:{0, 0}") {
                        v
                    } else {
                        let value = make(nib);
                        nib.shared("size:{0, 0}".into(), || value)
                    }
                }
                other => return fail(format!("a runtime attribute of type {other} is not supported by this ibtool")),
            };
            let key_path = nib.string(key_path);
            pairs.push(Value::New(Object::new("UINibKeyValuePair", vec![("UIObject", reference(name)), ("UIValue", value), ("UIKeyPath", key_path)])));
        }
    }
    Ok(pairs)
}

/// A switch, slider, stepper, activity indicator or progress view: a
/// non-opaque view laid out as
/// usual, with its own values after its large content properties, and
/// its value-changed actions on the controller.
fn simple_control(nib: &mut Nib, scene: &mut Scene, n: Node, name: &str, f: &Frame, mut values: Vec<(&'static str, Value)>) -> Result<Object, String> {
    let tag = n.tag_name().name();
    let mut allowed = vec![
        ("opaque", Some("NO")), ("contentMode", Some("scaleToFill")), ("hidden", Some("YES")), ("tag", None), ("alpha", None),
        ("fixedFrame", Some("YES")), ("translatesAutoresizingMaskIntoConstraints", Some("NO")), ("id", None),
        ("horizontalHuggingPriority", None), ("verticalHuggingPriority", None), ("horizontalCompressionResistancePriority", None),
        ("verticalCompressionResistancePriority", None),
    ];
    let mut children_allowed = vec!["rect", "autoresizingMask", "constraints", "connections", "accessibility", "userDefinedRuntimeAttributes"];
    match tag {
        "switch" => {
            allowed.extend([
                ("contentHorizontalAlignment", Some("center")),
                ("contentVerticalAlignment", Some("center")), ("on", Some("YES")), ("enabled", Some("NO")), ("selected", Some("YES")),
                ("customClass", None), ("customModule", None), ("customModuleProvider", None),
            ]);
            children_allowed.push("color");
        }
        "slider" => {
            allowed.extend([
                ("contentHorizontalAlignment", Some("center")), ("contentVerticalAlignment", Some("center")), ("value", None), ("minValue", None),
                ("maxValue", None), ("continuous", Some("NO")), ("enabled", Some("NO")),
            ]);
            children_allowed.push("color");
        }
        "stepper" => {
            allowed.extend([
                ("contentHorizontalAlignment", Some("center")), ("contentVerticalAlignment", Some("center")), ("value", None),
                ("minimumValue", None), ("maximumValue", None), ("stepValue", None), ("continuous", Some("NO")), ("autorepeat", Some("NO")),
                ("wraps", Some("YES")), ("enabled", Some("NO")), ("clipsSubviews", Some("YES")),
            ]);
            children_allowed.push("color");
        }
        "progressView" => {
            allowed.extend([("progress", None), ("progressViewStyle", Some("bar"))]);
            children_allowed.push("color");
        }
        "pageControl" => {
            allowed.extend([
                ("contentHorizontalAlignment", Some("center")), ("contentVerticalAlignment", Some("center")), ("numberOfPages", None),
                ("currentPage", None), ("hidesForSinglePage", Some("YES")),
            ]);
            children_allowed.push("color");
        }
        _ => {
            allowed.extend([
                ("hidesWhenStopped", Some("YES")),
                ("animating", Some("YES")), ("style", None), ("userInteractionEnabled", Some("NO")),
                ("customClass", None), ("customModule", None), ("customModuleProvider", None),
            ]);
            children_allowed.push("color");
        }
    }
    only_attributes(n, &allowed)?;
    // A progress view is laid out at least 4 tall, a bar's one less than its
    // frame (five probes); a bar under 4 isn't established. Its opacity as
    // the document gives it is the only one probed.
    if tag == "progressView" {
        if n.attribute("opaque").is_none() {
            return fail("an opaque progress view is not supported by this ibtool");
        }
        let h = match n.attribute("progressViewStyle") {
            Some(_) if f.h >= 4.0 => f.h - 1.0,
            Some(_) => return fail("a bar progress view under 4 points tall is not supported by this ibtool"),
            None => f.h.max(4.0),
        };
        values.clear();
        geometry(&mut values, &Frame { h, ..*f });
    }
    only_children(n, &children_allowed)?;
    // Runtime attributes as any view's, the nib's key-value pairs, a
    // switch's after its frame's (a corpus storyboard's steppers and
    // switches).
    let mut own_pairs: Vec<(String, Value)> = runtime_attributes(nib, n, name)?.into_iter().map(|p| (name.to_string(), p)).collect();
    if tag != "switch" {
        scene.pairs.append(&mut own_pairs);
    }
    // An accessibility configuration as any view's (two probes).
    accessibility(nib, scene, n, name)?;
    for c in children(n, "connections") {
        only_children(c, &["action"])?;
        if matches!(tag, "activityIndicatorView" | "progressView") && c.has_children() {
            return fail(format!("a {tag}'s actions are not supported by this ibtool"));
        }
        // Any of UIControlEvents (one probe for a slider's).
        for a in children(c, "action") {
            only_attributes(a, &[("selector", None), ("destination", None), ("eventType", None), ("id", None)])?;
            let Some(target) = action_target(scene, a)? else { continue };
            scene.actions.push((attr(a, "selector")?.to_string(), name.to_string(), control_event(attr(a, "eventType")?)?, target.into()));
        }
    }
    let colors: Vec<&str> = children(n, "color").map(|c| c.attribute("key").unwrap_or("")).collect();
    let known: &[&str] = match tag {
        "switch" => &["onTintColor"],
        "slider" => &["minimumTrackTintColor", "maximumTrackTintColor", "thumbTintColor"],
        "stepper" => &["backgroundColor", "tintColor"],
        "progressView" => &["progressTintColor", "trackTintColor", "tintColor"],
        "pageControl" => &["pageIndicatorTintColor", "currentPageIndicatorTintColor"],
        _ => &["color"],
    };
    if tag == "progressView" && n.attribute("progressViewStyle").is_some() && !colors.is_empty() {
        return fail("a bar progress view's colours are not supported by this ibtool");
    }
    if let Some(other) = colors.iter().find(|c| !known.contains(c)) {
        return fail(format!("a {tag}'s {other} colour is not supported by this ibtool"));
    }
    // An activity indicator hidden when stopped and not animating is hidden.
    // Hidden as well, it is hidden once (two probes).
    let hidden_when_stopped = tag == "activityIndicatorView" && n.attribute("hidesWhenStopped").is_some() && n.attribute("animating").is_none();

    if tag == "stepper" {
        if let Some(c) = child(n, "color", "backgroundColor") {
            values.push(("UIBackgroundColor", color(nib, c)?));
        }
    }
    values.push(("UIDeepDrawRect", Value::Bool(true)));
    // Opaque unless it says it isn't, which every one saved by Interface
    // Builder does (sliders, steppers and page controls: 23 probes).
    if n.attribute("opaque").is_none() {
        if hidden_when_stopped || !matches!(tag, "slider" | "stepper" | "pageControl") {
            return fail(format!("an opaque {tag} is not supported by this ibtool"));
        }
        values.push(("UIOpaque", Value::Bool(true)));
    }
    if hidden_when_stopped {
        values.push(("UIHidden", Value::Bool(true)));
    }
    hidden_and_tag(&mut values, n)?;
    values.dedup_by(|a, b| a.0 == "UIHidden" && b.0 == "UIHidden");
    // Hidden but neither animating nor hiding when stopped, it isn't
    // archived hidden (eight probes, every combination).
    if tag == "activityIndicatorView" && n.attribute("hidesWhenStopped").is_none() && n.attribute("animating").is_none() {
        values.retain(|v| v.0 != "UIHidden");
    }
    if n.attribute("userInteractionEnabled").is_some() {
        values.push(("UIUserInteractionDisabled", Value::Bool(true)));
    }
    values.push(("UIAutoresizeSubviews", Value::Bool(true)));
    values.extend(mask_key(nib, scene, n)?);
    // A stepper's clipping right after its mask (one probe); beside an
    // alpha it isn't established.
    if n.attribute("clipsSubviews").is_some() {
        if n.attribute("alpha").is_some() {
            return fail("a clipping stepper with an alpha is not supported by this ibtool");
        }
        values.push(("UIClipsToBounds", Value::Bool(true)));
    }
    alpha(&mut values, n)?;
    // A progress view's in the same place (a corpus storyboard).
    if matches!(tag, "stepper" | "progressView") {
        if let Some(c) = child(n, "color", "tintColor") {
            values.push(("UITintColor", color(nib, c)?));
        }
    }
    if does_not_translate(scene, n) {
        values.push(("UIViewDoesNotTranslateAutoresizingMaskIntoConstraints", Value::Bool(true)));
    }
    if let Some(own) = own_constraints(nib, scene, n, name)? {
        values.push(("UIViewAutolayoutConstraints", own));
    }
    // Hugging (each 250 unless given) is written unless it is the control's
    // own: 250 across and 750 down for a slider or progress view, 750 both
    // ways for the others (sixteen combinations of each). Then compression
    // resistance, each 750 unless given, if either is.
    let priority = |k: &str| n.attribute(k).unwrap_or("250");
    let (h, v) = (priority("horizontalHuggingPriority"), priority("verticalHuggingPriority"));
    let default = if matches!(tag, "slider" | "progressView") { ("250", "750") } else { ("750", "750") };
    if (h, v) != default {
        values.push(("UIViewContentHuggingPriority", nib.string(&format!("{{{h}, {v}}}"))));
    }
    compression_resistance(nib, &mut values, n);
    values.push(("UIViewSemanticContentAttribute", Value::Int(0)));
    nib.large_content(&mut values);
    let class = match tag {
        "switch" => {
            // Selected before its enabled flag (a corpus storyboard); beside
            // disabled it isn't established.
            if n.attribute("selected").is_some() {
                if n.attribute("enabled").is_some() {
                    return fail("a selected, disabled switch is not supported by this ibtool");
                }
                values.push(("UISelected", Value::Bool(true)));
            }
            if n.attribute("enabled").is_some() {
                values.push(("UIDisabled", Value::Bool(true)));
            } else {
                values.push(("UISwitchEnabled", Value::Bool(true)));
            }
            if n.attribute("on").is_some() {
                values.push(("UISwitchOn", Value::Bool(true)));
            }
            if let Some(c) = child(n, "color", "onTintColor") {
                values.push(("UISwitchOnTintColor", color(nib, c)?));
            }
            // Its fixed size is set back to its frame as the nib loads, the
            // numbers as NSStringFromCGRect writes them, to 17 significant
            // digits (a corpus storyboard's laid-out third of a point).
            let g = cf::xml::format_real;
            let rect = nib.string(&format!("{{{{{}, {}}}, {{{}, {}}}}}", g(f.x), g(f.y), g(f.w), g(f.h)));
            let value = Value::New(Object::new("NSValue", vec![("NS.special", Value::Int(3)), ("NS.rectval", rect)]));
            let key_path = nib.string("frame");
            scene.pairs.push((name.to_string(), Value::New(Object::new("UINibKeyValuePair", vec![("UIObject", reference(name)), ("UIValue", value), ("UIKeyPath", key_path)]))));
            scene.pairs.append(&mut own_pairs);
            scene.switch_frames.push(name.to_string());
            "UISwitch"
        }
        "slider" => {
            if n.attribute("enabled").is_some() {
                values.push(("UIDisabled", Value::Bool(true)));
            }
            let value = |k: &str, default: f64| n.attribute(k).map(number).transpose().map(|v| v.unwrap_or(default));
            // A value of 0, or none, is left out (two probes).
            let current = value("value", 0.0)?;
            if current != 0.0 {
                values.push(("UIValue", Value::Float(current as f32)));
            }
            let (min, max) = (value("minValue", 0.0)?, value("maxValue", 1.0)?);
            if min != 0.0 {
                values.push(("UIMinValue", Value::Float(min as f32)));
            }
            if max != 1.0 {
                values.push(("UIMaxValue", Value::Float(max as f32)));
            }
            if n.attribute("continuous").is_some() {
                values.push(("UIContinuous", Value::Bool(false)));
            }
            for (key, value_key) in [("minimumTrackTintColor", "UIMinimumTintColor"), ("maximumTrackTintColor", "UIMaximumTintColor"), ("thumbTintColor", "UIThumbTintColor")] {
                if let Some(c) = child(n, "color", key) {
                    values.push((value_key, color(nib, c)?));
                }
            }
            values.push(("UIBehavioralStyle", Value::Int(0)));
            "UISlider"
        }
        "stepper" => {
            if n.attribute("enabled").is_some() {
                values.push(("UIDisabled", Value::Bool(true)));
            }
            // Each written when it isn't UIStepper's default; a maximum the
            // document leaves out is 0, not UIStepper's 100.
            for (k, key, default) in [("value", "UIValue", 0.0), ("minimumValue", "UIMinimumValue", 0.0), ("maximumValue", "UIMaximumValue", 100.0), ("stepValue", "UIStepValue", 1.0)] {
                let missing = if k == "stepValue" { 1.0 } else { 0.0 };
                let v = n.attribute(k).map(number).transpose()?.unwrap_or(missing);
                if v != default {
                    values.push((key, Value::Double(v)));
                }
            }
            for (k, key) in [("continuous", "UIContinuous"), ("autorepeat", "UIAutorepeat")] {
                if n.attribute(k).is_some() {
                    values.push((key, Value::Bool(false)));
                }
            }
            if n.attribute("wraps").is_some() {
                values.push(("UIWraps", Value::Bool(true)));
            }
            "UIStepper"
        }
        "progressView" => {
            // A progress of 0, or none, is left out; the colours follow.
            let progress = n.attribute("progress").map(number).transpose()?.unwrap_or(0.0);
            if progress != 0.0 {
                values.push(("UIProgress", Value::Float(progress as f32)));
            }
            for (key, value_key) in [("progressTintColor", "UIProgressProgressTintColor"), ("trackTintColor", "UIProgressTrackTintColor")] {
                if let Some(c) = child(n, "color", key) {
                    values.push((value_key, color(nib, c)?));
                }
            }
            if n.attribute("progressViewStyle").is_some() {
                values.push(("UIProgressViewStyle", Value::Int(1)));
            }
            "UIProgressView"
        }
        "pageControl" => {
            // Its pages and current page, the current page's indicator tint
            // and the others', and hiding for a single page (four probes;
            // tints beside hiding aren't established).
            let pages = n.attribute("numberOfPages").ok_or("a page control without a number of pages is not supported by this ibtool")?;
            let pages = pages.parse::<i64>().map_err(|_| format!("numberOfPages=\"{pages}\" is not supported by this ibtool"))?;
            let current = n.attribute("currentPage").map_or(Ok(0), str::parse::<i64>).map_err(|_| "a page control's current page is not a number")?;
            values.push(("UINumberOfPages", Value::Int(pages)));
            values.push(("UICurrentPage", Value::Int(current)));
            if !colors.is_empty() && n.attribute("hidesForSinglePage").is_some() {
                return fail("a page control's colours beside hiding for a single page are not supported by this ibtool");
            }
            for (key, value_key) in [("currentPageIndicatorTintColor", "UICurrentPageIndicatorTintColor"), ("pageIndicatorTintColor", "UIPageIndicatorTintColor")] {
                if let Some(c) = child(n, "color", key) {
                    values.push((value_key, color(nib, c)?));
                }
            }
            if n.attribute("hidesForSinglePage").is_some() {
                values.push(("UIHideForSinglePage", Value::Bool(true)));
            }
            "UIPageControl"
        }
        _ => {
            // The modern style and the legacy one.
            let tvos = nib.platform == Platform::Tvos;
            let (modern, legacy) = match attr(n, "style")? {
                // tvOS has styles of its own, and no tint (14 probes).
                "medium" if tvos => (19, 19),
                "large" if tvos => (20, 20),
                _ if tvos => return fail("a tvOS activity indicator other than medium or large is not supported by this ibtool"),
                "medium" => (100, 1),
                "large" => (101, 0),
                "whiteLarge" => (0, 0),
                "white" => (1, 1),
                "gray" => (2, 2),
                other => return fail(format!("activity indicator style {other} is not supported by this ibtool")),
            };
            values.push(("UIActivityIndicatorViewStyle-Modern", Value::Int(modern)));
            values.push(("UIActivityIndicatorViewStyle", Value::Int(legacy)));
            // Not hiding when stopped, then animating (five probes, every
            // style).
            if n.attribute("hidesWhenStopped").is_none() {
                values.push(("UIHidesWhenStopped", Value::Bool(false)));
            }
            if n.attribute("animating").is_some() {
                values.push(("UIAnimating", Value::Bool(true)));
            }
            // A colour is its tint too; a modern style's tint is otherwise
            // the secondary label colour.
            match child(n, "color", "color") {
                Some(c) => {
                    let c = color(nib, c)?;
                    let Value::New(o) = c else { return fail("a shared activity indicator colour is not supported by this ibtool") };
                    let colour_name = o.name.clone().unwrap_or_else(|| nib.fresh());
                    values.push(("UIColor", Value::New(o.named(colour_name.clone()))));
                    values.push(("UITintColor", reference(colour_name)));
                    values.push(("UIDisableUpdateColorOnTraitCollectionChange", Value::Bool(true)));
                }
                None => {
                    values.push(("UIColor", Value::Nil));
                    if modern >= 100 {
                        values.push(("UITintColor", system_color_named(nib, "secondaryLabelColor")?));
                    }
                }
            }
            "UIActivityIndicatorView"
        }
    };
    // A switch's or an activity indicator's custom class is swapped in, last
    // (sixteen documents); the attribute is refused above on the others.
    if n.attribute("customClass").is_some() {
        let runtime = runtime_class_name(n, scene.module, class)?;
        values.push(("UIClassName", nib.string(&runtime)));
        values.push(("UIOriginalClassName", nib.string(class)));
        return Ok(Object::new("UIClassSwapper", values));
    }
    Ok(Object::new(class, values))
}

/// The layout margins a view's document gives it, top, left (or leading),
/// bottom and right (or trailing), and whether they are directional.
fn layout_margins(n: Node) -> Result<Option<([f64; 4], bool)>, String> {
    Ok(match (child(n, "edgeInsets", "layoutMargins"), child(n, "directionalEdgeInsets", "directionalLayoutMargins")) {
        (None, None) => None,
        (Some(m), None) => Some((insets(m, "left", "right")?, false)),
        (None, Some(m)) => Some((insets(m, "leading", "trailing")?, true)),
        _ => return fail("a view with both layout margins and directional ones is not supported by this ibtool"),
    })
}

/// The attributes `margins` reads.
const MARGINS: [&str; 3] = ["insetsLayoutMarginsFromSafeArea", "layoutMarginsFollowReadableWidth", "preservesSuperviewLayoutMargins"];

/// What a view's document says of its layout margins, in the one place and
/// order they have in any view: after its constraints, guides and
/// priorities, before its restoration identifier and
/// `UIViewSemanticContentAttribute` (docs/clean-room/ibtool.md, "Layout
/// margins"). Its margins (top, left, bottom, right, or leading and
/// trailing), whether they follow the readable width, whether it preserves
/// its superview's, whether they are directional, and whether it insets
/// them from the safe area.
fn margins(values: &mut Vec<(&'static str, Value)>, n: Node) -> Result<(), String> {
    margins_or(values, n, None)
}

/// `margins`, with the ones a view has when its document gives none.
fn margins_or(values: &mut Vec<(&'static str, Value)>, n: Node, default: Option<([f64; 4], bool)>) -> Result<(), String> {
    let margins = layout_margins(n)?.or(default);
    if let Some((m, _)) = margins {
        values.push(("UIViewLayoutMargins", doubles(&m)));
    }
    if children(n, "edgeInsets").chain(children(n, "directionalEdgeInsets")).count() > 1 {
        return fail("a view's other edge insets are not supported by this ibtool");
    }
    let [inset, follow, preserve] = MARGINS.map(|a| n.attribute(a));
    if follow.is_some() {
        values.push(("UIViewLayoutMarginsFollowReadableWidth", Value::Bool(true)));
    }
    if preserve.is_some() {
        values.push(("UIViewPreservesSuperviewMargins", Value::Bool(true)));
        values.push(("UIViewPreservesSpecificSuperviewMargins", Value::Int(15)));
    }
    if margins.is_some_and(|(_, directional)| directional) {
        values.push(("UIViewLayoutMarginsAreDirectional", Value::Bool(true)));
    }
    // Turned on, the default, it changes nothing (one probe).
    match inset {
        None | Some("YES") => {}
        Some("NO") => values.push(("UIViewInsetsLayoutMarginsFromSafeArea", Value::Int(0))),
        Some(other) => return fail(format!("insetsLayoutMarginsFromSafeArea=\"{other}\" is not supported by this ibtool")),
    }
    Ok(())
}

/// A view's `<dataDetectorType>`, as UIDataDetectorTypes (phone numbers 1,
/// links 2, addresses 4, calendar events 8: four probes), if it has one.
fn data_detectors(n: Node) -> Result<Option<i64>, String> {
    let Some(d) = child(n, "dataDetectorType", "dataDetectorTypes") else { return Ok(None) };
    only_attributes(d, &[("key", None), ("phoneNumber", Some("YES")), ("link", Some("YES")), ("address", Some("YES")), ("calendarEvent", Some("YES"))])?;
    let bits = [("phoneNumber", 1), ("link", 2), ("address", 4), ("calendarEvent", 8)];
    Ok(Some(bits.iter().filter(|(a, _)| d.attribute(*a).is_some()).map(|(_, b)| b).sum()))
}

/// A view's `UIRestorationIdentifier`, just before
/// `UIViewSemanticContentAttribute`.
fn restoration_identifier(nib: &mut Nib, values: &mut Vec<(&'static str, Value)>, n: Node) {
    if let Some(r) = n.attribute("restorationIdentifier") {
        values.push(("UIRestorationIdentifier", nib.string(r)));
    }
}

/// A view's `UIHidden` and `UITag`, after `UIOpaque`.
fn hidden_and_tag(values: &mut Vec<(&'static str, Value)>, n: Node) -> Result<(), String> {
    if n.attribute("hidden").is_some() {
        values.push(("UIHidden", Value::Bool(true)));
    }
    if let Some(tag) = n.attribute("tag") {
        values.push(("UITag", Value::Int(tag.parse().map_err(|_| format!("not a number: {tag}"))?)));
    }
    Ok(())
}

/// A view's compression resistance, each 750 unless given, if either is.
fn compression_resistance(nib: &mut Nib, values: &mut Vec<(&'static str, Value)>, n: Node) {
    let resistance = (n.attribute("horizontalCompressionResistancePriority"), n.attribute("verticalCompressionResistancePriority"));
    if resistance != (None, None) {
        let (h, v) = (resistance.0.unwrap_or("750"), resistance.1.unwrap_or("750"));
        values.push(("UIViewContentCompressionResistancePriority", nib.string(&format!("{{{h}, {v}}}"))));
    }
}

/// A view's `UIAlpha`, after its autoresizing mask.
fn alpha(values: &mut Vec<(&'static str, Value)>, n: Node) -> Result<(), String> {
    if let Some(alpha) = n.attribute("alpha") {
        values.push(("UIAlpha", Value::Float(number(alpha)? as f32)));
    }
    Ok(())
}

/// A view's `<accessibility>`, as its nib's configuration of the view
/// (`name`): hint, identifier, label, traits (UIAccessibilityTraits) and
/// whether it is an element, those given.
fn accessibility(nib: &mut Nib, scene: &mut Scene, n: Node, name: &str) -> Result<(), String> {
    let Some(a) = child(n, "accessibility", "accessibilityConfiguration") else { return Ok(()) };
    if children(n, "accessibility").count() > 1 {
        return fail("two accessibility configurations are not supported by this ibtool");
    }
    only_attributes(a, &[("key", None), ("hint", None), ("identifier", None), ("label", None)])?;
    only_children(a, &["accessibilityTraits", "bool"])?;
    // A hint and label are localizable (one probe); the identifier isn't.
    let id = attr(n, "id")?;
    let mut values = vec![("UIAccessibileObject", reference(name))];
    for (attribute, key) in [("hint", "UIAccessibilityHint"), ("identifier", "UIAccessibilityIdentifier"), ("label", "UIAccessibilityLabel")] {
        if let Some(v) = a.attribute(attribute) {
            let value = match attribute {
                "identifier" => nib.string(v),
                _ => nib.text(id, &format!("accessibility{}", if attribute == "hint" { "Hint" } else { "Label" }), v),
            };
            values.push((key, value));
        }
    }
    if let Some(t) = child(a, "accessibilityTraits", "traits") {
        let mut traits = 0;
        for at in t.attributes().filter(|at| at.name() != "key") {
            if at.value() != "YES" {
                return fail(format!("accessibility trait {}=\"{}\" is not supported by this ibtool", at.name(), at.value()));
            }
            traits |= match at.name() {
                "none" => 0,
                "button" => 1,
                "link" => 2,
                "image" => 4,
                "staticText" => 64,
                "notEnabled" => 256,
                "header" => 65536,
                other => return fail(format!("the accessibility trait {other} is not supported by this ibtool")),
            };
        }
        values.push(("UIAccessibilityTraits", nib.int_number(traits)));
    }
    for b in children(a, "bool") {
        only_attributes(b, &[("key", Some("isElement")), ("value", None)])?;
        let value = match attr(b, "value")? {
            "YES" => 1,
            "NO" => 0,
            other => return fail(format!("isElement=\"{other}\" is not supported by this ibtool")),
        };
        values.push(("UIIsAccessibilityElement", nib.int_number(value)));
    }
    scene.accessibility.push((name.to_string(), Value::New(Object::new("UIRuntimeAccessibilityConfiguration", values))));
    Ok(())
}

/// An `<edgeInsets>` or `<directionalEdgeInsets>` as top, `left`, bottom,
/// `right`.
fn insets(n: Node, left: &str, right: &str) -> Result<[f64; 4], String> {
    only_attributes(n, &[("key", None), ("top", None), (left, None), ("bottom", None), (right, None)])?;
    Ok([number(attr(n, "top")?)?, number(attr(n, left)?)?, number(attr(n, "bottom")?)?, number(attr(n, right)?)?])
}

/// Bounds and centre, each left out when zero.
fn geometry(values: &mut Vec<(&'static str, Value)>, f: &Frame) {
    if f.w != 0.0 || f.h != 0.0 {
        values.push(("UIBounds", doubles(&[0.0, 0.0, f.w, f.h])));
    }
    let center = [f.x + f.w / 2.0, f.y + f.h / 2.0];
    if center != [0.0, 0.0] {
        values.push(("UICenter", doubles(&center)));
    }
}

/// The UIKit class of a view element.
fn uikit_class(tag: &str) -> String {
    match tag {
        "view" => "UIView".into(),
        "wkWebView" => "WKWebView".into(),
        "mapView" => "MKMapView".into(),
        "sceneKitView" => "SCNView".into(),
        "arscnView" => "ARSCNView".into(),
        "arskView" => "ARSKView".into(),
        "activityIndicatorView" => "UIActivityIndicatorView".into(),
        _ => {
            let mut c = tag.chars();
            c.next().map_or_else(String::new, |f| format!("UI{}{}", f.to_ascii_uppercase(), c.as_str()))
        }
    }
}

fn view_name(id: &str) -> String {
    format!("view {id}")
}

/// The names of the views inside `view` in the order Xcode visits them: in a
/// storyboard its subviews in document order and then, from the last
/// visited, each one's own the same way; in a xib in document order, each
/// view before its subviews.
///
/// In a storyboard's cell each view's subviews come last to first (nine
/// documents of our own, two levels deep).
fn visited_views(view: Node, xib: bool, cell: bool) -> Result<Vec<String>, String> {
    let mut visit = Vec::new();
    if xib {
        for d in view.descendants().filter(|d| d.is_element() && d != &view && d.parent().is_some_and(|p| p.has_tag_name("subviews"))) {
            visit.push(view_name(attr(d, "id")?));
        }
        return Ok(visit);
    }
    let mut stack = vec![view];
    while let Some(v) = stack.pop() {
        let mut inside: Vec<Node> = children(v, "subviews").flat_map(|s| s.children().filter(|c| c.is_element())).collect();
        if cell {
            inside.reverse();
        }
        for s in inside {
            visit.push(view_name(attr(s, "id")?));
            stack.push(s);
        }
    }
    Ok(visit)
}

/// The order of the views in a cell's `content` for its accessibility
/// configurations. Three levels deep in a storyboard it isn't established.
fn cell_visit(content: Node, xib: bool, scene: &Scene) -> Result<Vec<String>, String> {
    let deep = |name: &str| name.strip_prefix("view ").is_some_and(|id| view_depth(content, id) > 2);
    if !xib && scene.accessibility.len() > 1 && scene.accessibility.iter().any(|a| deep(&a.0)) {
        return fail("accessibility settings of several views in a cell, one three levels deep, are not supported by this ibtool");
    }
    visited_views(content, xib, true)
}

/// Whether `name` is a view's, as `view_name` makes them.
fn is_view_name(name: &str) -> bool {
    name.starts_with("view ")
}

/// A document constraint's object name, by its id, for outlets to it.
fn constraint_name(c: Node) -> Result<String, String> {
    Ok(format!("constraint {}", attr(c, "id")?))
}

/// Whether a xib's first responder comes after its lone cell in the
/// document, as the nib's top-level objects and its objects then list it
/// (a corpus xib, 100 random ones).
fn responder_last(cell: Node) -> bool {
    cell.next_siblings().skip(1).any(|n| n.attribute("placeholderIdentifier") == Some("IBFirstResponder"))
}

/// Puts a lone cell's first responder after it among the nib's top-level
/// objects and its objects (`responder_last`).
fn move_responder(top: &mut [Value], objects: &mut [Value], cell: &str) {
    for list in [top, objects] {
        let is = |v: &Value, name: &str| match v {
            Value::Ref(r) => r == name,
            Value::New(o) => o.name.as_deref() == Some(name),
            _ => false,
        };
        if let (Some(r), Some(c)) = (list.iter().position(|v| is(v, "responder")), list.iter().position(|v| is(v, cell))) {
            if r < c {
                list[r..=c].rotate_left(1);
            }
        }
    }
}

/// A view a constraint names deeper than its holder's subviews.
#[derive(Clone)]
pub(crate) struct Pulled {
    holder: String,
    view: String,
    /// The first of the holder's constraints naming it, all of them
    /// excluded for the device; none when one is installed.
    excluded: Option<String>,
}

/// The views `holder`'s constraints pull up the objects, in their order.
fn pulled_by<'p>(pulled: &'p [Pulled], holder: &str) -> std::vec::IntoIter<&'p Pulled> {
    pulled.iter().filter(|p| p.holder == holder).collect::<Vec<_>>().into_iter()
}

/// What compiling a scene's view collects besides the view itself.
struct Scene<'a> {
    vc_id: &'a str,
    /// ibtool's `--module`.
    module: Option<&'a str>,
    /// Subviews in depth-first preorder, with their superview's name (None
    /// for the root view's), for the nib's objects.
    subviews: Vec<(Option<String>, String)>,
    /// The superview of the subviews being compiled.
    parent: Option<String>,
    /// Control actions: (selector, source, event mask, the placeholder they
    /// target), in depth-first order.
    actions: Vec<(String, String, i64, String)>,
    /// The ids of the segues controls trigger, in depth-first order; each is
    /// a `perform:` action on a placeholder of its own.
    segues: Vec<String>,
    /// The order the controller's nib lists them in, as indices into
    /// `segues`, when not theirs: a static table's cells' segues.
    segue_listing: Option<Vec<usize>>,
    /// Container views' `containerView` outlets: (the placeholder of the
    /// view's embed segue, the view).
    containers: Vec<(String, String)>,
    /// Controls' outlets to the controller: (label, the control).
    control_outlets: Vec<(String, String, String)>,
    /// The scene's gesture recognizers' ids, and the views whose
    /// `gestureRecognizers` they are, with each view's recognizers.
    gestures: Vec<String>,
    gesture_views: Vec<(String, Vec<String>)>,
    /// Views' outlets to other views: (label, the view, the destination).
    view_outlets: Vec<(String, String, String)>,
    /// Views' outlet collections other than their gesture recognizers:
    /// (label, the view, its class, the destinations).
    view_collections: Vec<(String, String, String, Vec<String>)>,
    /// Views' user-defined runtime attributes, as the nib's key-value
    /// pairs, and their accessibility configurations, each with the view's
    /// name: the nib lists them in the order of its objects.
    pairs: Vec<(String, Value)>,
    /// Visual effect views and their content views, whose subviews the
    /// objects list before their constraints.
    effect_contents: Vec<String>,
    /// Visual effect views' content views, whose subviews are listed with
    /// them in their effect view's turn.
    effect_content_views: Vec<String>,
    /// Subviews with a safe-area guide no constraint uses, once per
    /// placeholder guide the objects list in their turn.
    unused_guides: Vec<String>,
    /// Subviews' safe-area guides that constraints use, (guide id, view),
    /// and the views' `UIViewLayoutGuides` once a constraint defines them.
    safe_areas: Vec<(String, String)>,
    layout_guides: Vec<(String, Value)>,
    /// Views deeper than a holder's subviews that its constraints name,
    /// (holder, view) in their constraints' order: the objects list them
    /// after the holder's level (see the view nib's objects).
    held_pulled: Vec<Pulled>,
    /// Scroll views' content and frame layout guides: (id, identifier,
    /// scroll view), archived where a constraint first uses them.
    scroll_guides: Vec<(String, &'static str, String)>,
    /// The scroll guides already defined in the nib.
    defined_guides: Vec<String>,
    /// Toolbars' items, by toolbar, listed in their turn among the objects.
    toolbar_items: Vec<(String, Vec<String>)>,
    /// Toolbar items' custom views, by item, listed in the item's turn as
    /// if its subviews (two probes).
    item_views: Vec<(String, String)>,
    /// Whether this is a view controller's root view, whose objects list
    /// takes the toolbars' items.
    lists_toolbar_items: bool,
    accessibility: Vec<(String, Value)>,
    /// The switches whose frames are among the pairs.
    switch_frames: Vec<String>,
    /// The constraints subviews hold, with the holder's name, for the nib's
    /// objects.
    own_constraints: Vec<(String, String)>,
    /// Ids of the views some constraint is on.
    constrained: Vec<&'a str>,
    /// Ids of the legacy top and bottom layout guides.
    guides: Vec<(&'a str, &'static str)>,
}

impl<'a> Scene<'a> {
    /// A scene compiling `view`'s subviews into `parent` (None for a root
    /// view's).
    fn new(vc_id: &'a str, module: Option<&'a str>, view: Node<'a, '_>, parent: Option<String>) -> Self {
        Scene {
            vc_id,
            module,
            own_constraints: Vec::new(),
            constrained: constrained_views(view),
            subviews: Vec::new(),
            parent,
            actions: Vec::new(),
            segues: Vec::new(),
            segue_listing: None,
            containers: Vec::new(),
            control_outlets: Vec::new(),
            gestures: Vec::new(),
            gesture_views: Vec::new(),
            view_outlets: Vec::new(),
            view_collections: Vec::new(),
            pairs: Vec::new(),
            effect_contents: Vec::new(),
            effect_content_views: Vec::new(),
            unused_guides: Vec::new(),
            safe_areas: Vec::new(),
            layout_guides: Vec::new(),
            held_pulled: Vec::new(),
            scroll_guides: Vec::new(),
            defined_guides: Vec::new(),
            toolbar_items: Vec::new(),
            item_views: Vec::new(),
            lists_toolbar_items: false,
            accessibility: Vec::new(),
            switch_frames: Vec::new(),
            guides: Vec::new(),
        }
    }
}

/// A scene's segues as its controller's nib lists them, each with its
/// placeholder's index.
fn listed_segues<'a, 'i>(scene: &Scene, vc: Node<'a, 'i>) -> Vec<(usize, Node<'a, 'i>)> {
    let order: Vec<usize> = scene.segue_listing.clone().unwrap_or_else(|| (0..scene.segues.len()).collect());
    order.into_iter().filter_map(|i| vc.descendants().find(|d| d.attribute("id") == Some(scene.segues[i].as_str())).map(|n| (i, n))).collect()
}

/// A scroll view's attributes beyond a view's.
const SCROLLING: [&str; 16] = [
    "showsHorizontalScrollIndicator", "showsVerticalScrollIndicator", "alwaysBounceVertical", "alwaysBounceHorizontal", "pagingEnabled", "bouncesZoom",
    "directionalLockEnabled", "minimumZoomScale", "maximumZoomScale", "bounces", "scrollEnabled", "delaysContentTouches", "canCancelContentTouches",
    "keyboardDismissMode", "indicatorStyle", "contentInsetAdjustmentBehavior",
];

/// Whether a scrolling view scrolls, and what it does with its content's
/// touches: after its indicators (docs/clean-room/ibtool.md, "Attributes of
/// views").
fn scrolling_touches(values: &mut Vec<(&'static str, Value)>, n: Node) {
    if n.attribute("scrollEnabled").is_some() {
        values.push(("UIScrollDisabled", Value::Bool(true)));
    }
    if n.attribute("delaysContentTouches").is_some() {
        values.push(("UIDelaysContentTouches", Value::Bool(false)));
    }
    if n.attribute("canCancelContentTouches").is_some() {
        values.push(("UICanCancelContentTouches", Value::Bool(false)));
    }
}

/// A scrolling view's indicators' style (black 1, white 2).
fn indicator_style(values: &mut Vec<(&'static str, Value)>, n: Node) -> Result<(), String> {
    match n.attribute("indicatorStyle") {
        None | Some("default") => {}
        Some("black") => values.push(("UIIndicatorStyle", Value::Int(1))),
        Some("white") => values.push(("UIIndicatorStyle", Value::Int(2))),
        Some(other) => return fail(format!("indicatorStyle {other} is not supported by this ibtool")),
    }
    Ok(())
}

/// A date picker's dates: its own (`date`), its earliest and its latest.
fn picker_dates(n: Node, date: Option<f64>) -> Result<Vec<(&'static str, Value)>, String> {
    let mut dates = vec![("UIDate", date)];
    for (key, value) in [("minimumDate", "UIMinimumDate"), ("maximumDate", "UIMaximumDate")] {
        if let Some(d) = child(n, "date", key) {
            only_attributes(d, &[("key", None), ("timeIntervalSinceReferenceDate", None)])?;
            dates.push((value, Some(number(attr(d, "timeIntervalSinceReferenceDate")?)?)));
        }
    }
    Ok(dates.into_iter().filter_map(|(key, t)| Some((key, Value::New(Object::new("NSDate", vec![("NS.time", Value::Double(t?))]))))).collect())
}

/// How dragging a scrolling view dismisses the keyboard. Xcode stores nothing
/// for the two modes that spare an accessory view (six probes).
fn keyboard_dismissal(values: &mut Vec<(&'static str, Value)>, n: Node) -> Result<(), String> {
    match n.attribute("keyboardDismissMode") {
        None | Some("none" | "onDragWithAccessory" | "interactiveWithAccessory") => {}
        Some("onDrag") => values.push(("UIKeyboardDismissMode", Value::Int(1))),
        Some("interactive") => values.push(("UIKeyboardDismissMode", Value::Int(2))),
        Some(other) => return fail(format!("keyboardDismissMode {other} is not supported by this ibtool")),
    }
    Ok(())
}

/// UIScrollViewContentInsetAdjustmentBehavior: automatic unless given (never:
/// a corpus storyboard; the others: six probes).
fn inset_adjustment(n: Node) -> Result<Value, String> {
    match n.attribute("contentInsetAdjustmentBehavior") {
        None => Ok(Value::Int(0)),
        Some("scrollableAxes") => Ok(Value::Int(1)),
        Some("never") => Ok(Value::Int(2)),
        Some("always") => Ok(Value::Int(3)),
        Some(other) => fail(format!("contentInsetAdjustmentBehavior {other} is not supported by this ibtool")),
    }
}

/// A scroll view's own values, after its large content: its indicators,
/// paging, zoom bouncing, bounces, directional lock and zoom scales, as a
/// subview or a controller's root view (a corpus storyboard).
fn scroll_values(values: &mut Vec<(&'static str, Value)>, n: Node) -> Result<(), String> {
    values.push(("UIScrollViewIndicatorInsetAdjustmentBehavior", Value::Int(1)));
    indicator_style(values, n)?;
    if n.attribute("bounces").is_some() {
        values.push(("UIBounceEnabled", Value::Bool(false)));
    }
    if n.attribute("showsHorizontalScrollIndicator").is_some() {
        values.push(("UIShowsHorizontalScrollIndicator", Value::Bool(false)));
    }
    if n.attribute("showsVerticalScrollIndicator").is_some() {
        values.push(("UIShowsVerticalScrollIndicator", Value::Bool(false)));
    }
    scrolling_touches(values, n);
    // Paging after the indicators, not bouncing zoom leaving
    // `UIBouncesZoom` out, then a vertical bounce and a horizontal one (a
    // corpus storyboard, as a collection view's, and a probe with both).
    if n.attribute("pagingEnabled").is_some() {
        values.push(("UIPagingEnabled", Value::Bool(true)));
    }
    if n.attribute("bouncesZoom").is_none() {
        values.push(("UIBouncesZoom", Value::Bool(true)));
    }
    if n.attribute("alwaysBounceVertical").is_some() {
        values.push(("UIAlwaysBounceVertical", Value::Bool(true)));
    }
    if n.attribute("alwaysBounceHorizontal").is_some() {
        values.push(("UIAlwaysBounceHorizontal", Value::Bool(true)));
    }
    if n.attribute("directionalLockEnabled").is_some() {
        values.push(("UIDirectionalLockEnabled", Value::Bool(true)));
    }
    for (a, key) in [("minimumZoomScale", "UIMinimumZoomScale"), ("maximumZoomScale", "UIMaximumZoomScale")] {
        if let Some(z) = n.attribute(a) {
            values.push((key, Value::Float(number(z)? as f32)));
        }
    }
    // How dragging dismisses the keyboard after its zoom scales (a probe).
    keyboard_dismissal(values, n)?;
    values.push(("UIScrollViewContentInsetAdjustmentBehavior", inset_adjustment(n)?));
    Ok(())
}

/// A view's content hugging priorities, each 250 unless given.
fn hugging(nib: &mut Nib, n: Node) -> Value {
    let h = n.attribute("horizontalHuggingPriority").unwrap_or("250");
    let v = n.attribute("verticalHuggingPriority").unwrap_or("250");
    nib.string(&format!("{{{h}, {v}}}"))
}

/// A view's hugging where the document gives any: 250 both ways, the
/// default, isn't written (219 probes, of twelve kinds of view on iOS and
/// eleven on tvOS).
fn given_hugging(nib: &mut Nib, values: &mut Vec<(&'static str, Value)>, n: Node) {
    let given = ["horizontalHuggingPriority", "verticalHuggingPriority"].map(|k| n.attribute(k));
    if given.iter().any(|p| p.is_some_and(|p| p != "250")) {
        values.push(("UIViewContentHuggingPriority", hugging(nib, n)));
    }
}

/// A label's or text field's `textAlignment`: NSTextAlignment, left when
/// the document gives none.
fn text_alignment(s: Option<&str>) -> Result<i64, String> {
    Ok(match s {
        None | Some("left") => 0,
        Some("center") => 1,
        Some("right") => 2,
        Some("justified") => 3,
        Some("natural") => 4,
        Some(other) => return fail(format!("textAlignment {other} is not supported by this ibtool")),
    })
}

/// A view's autoresizing mask: flexible right and bottom margins (36) when
/// it has none, or in a storyboard when it doesn't translate it into
/// constraints, as `does_not_translate` decides; otherwise the document's,
/// whether or not it says `translatesAutoresizingMaskIntoConstraints="NO"`
/// (ten probes: labels, buttons and switches, constrained or not,
/// translating or not). A xib deploying to iOS 17 or later keeps the
/// document's either way (four probes: labels and plain views, in a view
/// and a cell); one deploying earlier is a storyboard's (a corpus xib at
/// iOS 12 to 18).
fn document_mask(nib: &Nib, scene: &Scene, n: Node) -> Result<i64, String> {
    match children(n, "autoresizingMask").next() {
        Some(m) if !does_not_translate(scene, n) || !nib.as_storyboard("a view not translating its autoresizing mask")? => autoresizing_mask(m),
        _ => Ok(36),
    }
}

/// `UIAutoresizingMask` for `document_mask`, left out when empty as UIKit
/// leaves out defaults (1,631 probes, each kind of view and place without a
/// mask and with six, in xibs and storyboards at iOS 16, xibs at 18 too).
fn mask_key(nib: &Nib, scene: &Scene, n: Node) -> Result<Option<(&'static str, Value)>, String> {
    let mask = document_mask(nib, scene, n)?;
    Ok((mask != 0).then_some(("UIAutoresizingMask", Value::Int(mask))))
}

/// Whether a view is archived as not translating its autoresizing mask:
/// when the document says so and a constraint is on it.
fn does_not_translate(scene: &Scene, n: Node) -> bool {
    n.attribute("translatesAutoresizingMaskIntoConstraints").is_some() && n.attribute("id").is_some_and(|id| scene.constrained.contains(&id))
}

/// The ids of the views the constraints in `view` are on: their items, the
/// views whose own constraints name no first item, and a stack view's
/// arranged subviews, which it constrains to itself (and so the stack view
/// too, two probes).
fn constrained_views<'a>(view: Node<'a, '_>) -> Vec<&'a str> {
    let mut ids = Vec::new();
    for stack in view.descendants().filter(|d| d.has_tag_name("stackView")) {
        for s in children(stack, "subviews") {
            let before = ids.len();
            ids.extend(s.children().filter(|c| c.is_element()).filter_map(|c| c.attribute("id")));
            if ids.len() > before {
                ids.extend(stack.attribute("id"));
            }
        }
    }
    for c in view.descendants().filter(|d| d.has_tag_name("constraint")) {
        let owner = c.parent().and_then(|p| p.parent()).and_then(|v| v.attribute("id"));
        ids.extend(c.attribute("firstItem").or(owner));
        ids.extend(c.attribute("secondItem"));
    }
    ids
}

/// The ids of the constraints `n` holds that its default variation
/// excludes: those Interface Builder doesn't install (Installed unchecked).
/// Size classes' variations are `size_masks`.
fn excluded_constraints<'a>(n: Node<'a, '_>) -> Result<Vec<&'a str>, String> {
    let mut ids = Vec::new();
    for v in children(n, "variation") {
        if v.attribute("key") != Some("default") {
            continue;
        }
        only_attributes(v, &[("key", None)])?;
        only_children(v, &["mask"])?;
        for m in children(v, "mask") {
            only_attributes(m, &[("key", None)])?;
            only_children(m, &["exclude"])?;
            match attr(m, "key")? {
                "constraints" => {
                    for e in children(m, "exclude") {
                        only_attributes(e, &[("reference", None)])?;
                        ids.push(attr(e, "reference")?);
                    }
                }
                // Its subviews it leaves out are `default_excluded_subviews`'.
                "subviews" => {}
                other => return fail(format!("a default variation of {other} is not supported by this ibtool")),
            }
        }
    }
    if ids.is_empty() && default_excluded_subviews(n)?.is_empty() && children(n, "variation").any(|v| v.attribute("key") == Some("default")) {
        return fail("a variation that excludes no constraints is not supported by this ibtool");
    }
    Ok(ids)
}

/// The ids of the subviews `n`'s default variation leaves out (Installed
/// unchecked), which a size class may put back.
/// The element holding a view's subviews: an old-format collection view
/// cell's content view (a `<view key="contentView">` without an id), whose
/// masks and constraints the cell holds; any other view itself.
fn subviews_holder<'a, 'i>(n: Node<'a, 'i>) -> Node<'a, 'i> {
    match n.children().find(|c| c.has_tag_name("view") && c.attribute("key") == Some("contentView") && c.attribute("id").is_none()) {
        Some(content) if n.has_tag_name("collectionViewCell") => content,
        _ => n,
    }
}

fn default_excluded_subviews<'a>(n: Node<'a, '_>) -> Result<Vec<&'a str>, String> {
    let mut ids = Vec::new();
    for v in children(n, "variation").filter(|v| v.attribute("key") == Some("default")) {
        for m in children(v, "mask").filter(|m| m.attribute("key") == Some("subviews")) {
            for e in children(m, "exclude") {
                only_attributes(e, &[("reference", None)])?;
                ids.push(attr(e, "reference")?);
            }
        }
    }
    Ok(ids)
}

/// Whether a size class's variation sets only an attribute its view
/// compiles: a stack view's axis or a label's font.
fn attribute_variation(v: Node) -> bool {
    let attributes: Vec<&str> = v.attributes().map(|a| a.name()).collect();
    let elements: Vec<Node> = v.children().filter(|c| c.is_element()).collect();
    match v.parent().map(|p| p.tag_name().name()) {
        Some("stackView") => attributes.len() > 1 && attributes.iter().all(|a| matches!(*a, "key" | "axis" | "spacing")) && elements.is_empty(),
        Some("label") => attributes == ["key"] && elements.len() == 1 && elements[0].has_tag_name("fontDescription"),
        _ => false,
    }
}

/// A size class variation's traits, as a `UITraitCollection`'s built-in
/// traits: the horizontal size class before the vertical, compact 1 and
/// regular 2 (three corpus documents).
fn size_class_traits(key: &str) -> Result<Vec<(&'static str, i64)>, String> {
    let mut traits = Vec::new();
    for part in key.split('-') {
        let (name, value) = part.split_once('=').ok_or_else(|| format!("variation {key} is not supported by this ibtool"))?;
        let trait_name = match name {
            "widthClass" => "UITraitCollectionBuiltinTrait-_UITraitNameHorizontalSizeClass",
            "heightClass" => "UITraitCollectionBuiltinTrait-_UITraitNameVerticalSizeClass",
            _ => return fail(format!("variation {key} is not supported by this ibtool")),
        };
        let class = match value {
            "compact" => 1,
            "regular" => 2,
            _ => return fail(format!("variation {key} is not supported by this ibtool")),
        };
        if traits.iter().any(|t: &(&str, i64)| t.0 == trait_name) {
            return fail(format!("variation {key} is not supported by this ibtool"));
        }
        traits.push((trait_name, class));
    }
    traits.sort_by_key(|t| t.0 != "UITraitCollectionBuiltinTrait-_UITraitNameHorizontalSizeClass");
    Ok(traits)
}

/// The size classes of a storyboard's device (horizontal, vertical:
/// compact 1, regular 2), which pick the variation a view is archived
/// with: an iPhone's compact and regular in portrait, a small one's both
/// compact in landscape, an iPad's both regular; none without a device
/// (seven probes). Other iPhones in landscape are refused. A xib's views
/// are archived with their defaults, whatever its device (two probes),
/// when it deploys to iOS 17 or later; deploying earlier, as a
/// storyboard's (two corpus xibs at iOS 12 and 16).
fn device_size_classes(nib: &Nib, n: Node) -> Result<Option<(i64, i64)>, String> {
    if nib.xib {
        // But for a pre-iOS 8 xib's runtime nib (`Idiom`).
        if nib.idiom.is_some() {
            return Ok(nib.idiom.filter(|i| i.runtime).map(|i| if i.pad { (2, 2) } else { (1, 2) }));
        }
        if !nib.as_storyboard("a size class variation")? {
            return Ok(None);
        }
    }
    let Some(device) = n.document().root_element().children().find(|c| c.has_tag_name("device")) else { return Ok(None) };
    let id = attr(device, "id")?;
    let landscape = device.attribute("orientation") == Some("landscape");
    Ok(Some(match (id.starts_with("ipad"), landscape) {
        (true, _) => (2, 2),
        (false, false) => (1, 2),
        (false, true) if ["retina3_5", "retina4_0", "retina4_7"].contains(&id) => (1, 1),
        _ => return fail(format!("a size class variation on device {id} in landscape is not supported by this ibtool")),
    }))
}

/// Whether a size class's traits (`size_class_traits`) hold on the
/// document's device.
fn traits_hold(traits: &[(&str, i64)], device: Option<(i64, i64)>) -> bool {
    let Some((h, v)) = device else { return false };
    traits.iter().all(|(name, class)| *class == if name.ends_with("HorizontalSizeClass") { h } else { v })
}

/// Records the view `name`'s attribute `key_path`, varied by size class
/// (`records`), with its default value.
fn record_attribute_variation(nib: &mut Nib, id: &str, name: &str, key_path: &'static str, records: Vec<(Vec<(&'static str, i64)>, Value)>, default: Value) -> Result<(), String> {
    if nib.variations.is_none() {
        return fail("a size class's variation of a view outside a controller's own view is not supported by this ibtool");
    }
    // Several size classes' records' order isn't established.
    if records.len() != 1 {
        return fail("variations of an attribute for several size classes are not supported by this ibtool");
    }
    nib.attribute_variations.push(AttributeVariation { view: name.to_string(), key_path, records, default, constants: None });
    nib.varied.push(id.to_string());
    Ok(())
}

/// Records the variation of the view `name` (`n` in the document), whose
/// constraints are `candidates` in the objects' order with their items;
/// the excluded ones are withheld from the view, to be encoded where the
/// objects list them. Its size classes' records (eleven probes and two
/// corpus storyboards): those its masks give, for each size class sorted
/// by key, adding the constraints it includes and removing those it
/// excludes, those on the subviews it leaves out, and all of its own in
/// the size classes its superview leaves it out; and its subviews' when it
/// leaves some out. A size class the device has, whose archived state
/// isn't established, is refused.
fn record_variation(nib: &mut Nib, n: Node, name: &str, excluded: &[&str], candidates: Vec<(Node, String, Vec<String>)>) -> Result<(), String> {
    let id = attr(n, "id")?;
    let masks = size_masks(n)?;
    let superview = n.parent().filter(|p| p.has_tag_name("subviews")).and_then(|p| p.parent());
    let superview_masks = match superview {
        Some(p) => size_masks(p)?,
        None => Vec::new(),
    };
    let left_out: Vec<&SizeMask> = superview_masks.iter().filter(|m| m.subviews.contains(&id)).collect();
    if !masks.is_empty() || !left_out.is_empty() {
        return record_size_classes(nib, n, name, excluded, candidates, &masks, &left_out);
    }
    if excluded.is_empty() {
        return Ok(());
    }
    let Some(variations) = nib.variations.as_mut() else {
        return fail("a variation of a view outside a controller's own view is not supported by this ibtool");
    };
    let mut names = Vec::new();
    for e in excluded {
        // An item's own aspect ratio held by this view is the item's, and
        // excluding it here changes nothing (two corpus xibs).
        let moved = candidates.first().and_then(|c| c.0.document().descendants().find(|d| d.has_tag_name("constraint") && d.attribute("id") == Some(*e)))
            .is_some_and(|d| d.attribute("firstItem").is_some() && d.attribute("firstItem") == d.attribute("secondItem"));
        if moved {
            continue;
        }
        match candidates.iter().find(|c| c.0.attribute("id") == Some(*e)) {
            Some(c) => names.push(c.1.clone()),
            None => return fail(format!("a variation excluding {e}, which isn't one of the view's own constraints, is not supported by this ibtool")),
        }
    }
    // Nothing left excluded is no variation at all (a corpus xib).
    if names.is_empty() {
        nib.varied.push(id.to_string());
        return Ok(());
    }
    variations.push(Variation { view: name.to_string(), candidates: candidates.into_iter().map(|c| (c.1, c.2)).collect(), excluded: names, default: true, classes: Vec::new(), subviews: None });
    nib.varied.push(id.to_string());
    Ok(())
}

/// `record_variation` for a view with size classes' masks, or one its
/// superview leaves out for some.
fn record_size_classes(nib: &mut Nib, n: Node, name: &str, excluded: &[&str], candidates: Vec<(Node, String, Vec<String>)>, masks: &[SizeMask], left_out: &[&SizeMask]) -> Result<(), String> {
    let id = attr(n, "id")?;
    let withheld_ids = device_withheld(nib, n, excluded)?;
    if nib.variations.is_none() {
        return fail("a variation of a view outside a controller's own view is not supported by this ibtool");
    }
    // A placeholder constraint, removed at build time, is in no record.
    let placeholder = |c: &str| n.document().descendants().any(|d| d.has_tag_name("constraint") && d.attribute("id") == Some(c) && d.attribute("placeholder").is_some());
    let named = |c: &str| -> Result<String, String> {
        candidates.iter().find(|k| k.0.attribute("id") == Some(c)).map(|k| k.1.clone()).ok_or_else(|| format!("a variation of {c}, which isn't one of the view's own constraints, is not supported by this ibtool"))
    };
    let mut default = Vec::new();
    for e in excluded.iter().filter(|c| !placeholder(c)) {
        default.push(named(e)?);
    }
    // A left-out subview's: without subviews of its own, and its
    // constraints all its own or this view's.
    for m in masks {
        for s in &m.subviews {
            let leaf = n.descendants().find(|d| d.is_element() && d.attribute("id") == Some(*s) && d.parent().and_then(|p| p.parent()) == Some(subviews_holder(n)));
            let Some(leaf) = leaf else { return fail("a size class leaving out anything but a subview is not supported by this ibtool") };
            if children(leaf, "subviews").next().is_some() {
                return fail("a size class leaving out a subview with subviews is not supported by this ibtool");
            }
            let elsewhere = n.document().descendants().filter(|d| d.has_tag_name("constraint")).any(|c| {
                let holder = c.parent().and_then(|cs| cs.parent());
                (c.attribute("firstItem") == Some(*s) || c.attribute("secondItem") == Some(*s)) && holder != Some(n) && holder != Some(leaf)
            });
            if elsewhere {
                return fail("a size class leaving out a subview other views' constraints name is not supported by this ibtool");
            }
        }
    }
    // Size classes of one trait first, then by key (30 probes of three to
    // five classes in random document order).
    fn class_order<'k>(k: &&'k str) -> (usize, &'k str) {
        (k.matches('=').count(), *k)
    }
    // A size class that only puts subviews back has no constraints' record
    // (a probe).
    let mut keys: Vec<&str> = masks.iter().filter(|m| m.constraints || m.subviews_included.is_empty()).map(|m| m.key).chain(left_out.iter().map(|m| m.key)).collect();
    keys.sort_by_key(class_order);
    keys.dedup();
    let mut classes = Vec::new();
    for key in keys {
        let own = masks.iter().find(|m| m.key == key);
        let traits = size_class_traits(key)?;
        let mut added = Vec::new();
        let mut removed = Vec::new();
        if let Some(m) = own {
            for c in m.include.iter().filter(|c| !placeholder(c)) {
                added.push(named(c)?);
            }
            for c in m.exclude.iter().filter(|c| !placeholder(c)) {
                removed.push(named(c)?);
            }
            for s in &m.subviews {
                let view = view_name(s);
                removed.extend(candidates.iter().filter(|k| k.2.contains(&view)).map(|k| k.1.clone()));
            }
        }
        if left_out.iter().any(|m| m.key == key) {
            removed = candidates.iter().map(|k| k.1.clone()).collect();
        }
        let mut unique = Vec::new();
        for r in removed {
            if !unique.contains(&r) {
                unique.push(r);
            }
        }
        let removed = unique;
        // A size class whose mask names only placeholder constraints still
        // has its record, empty (two probes, a corpus storyboard).
        if own.is_some() || !added.is_empty() || !removed.is_empty() {
            classes.push((traits, added, removed));
        }
    }
    // The subviews its default variation leaves out and its size classes
    // put back or leave out; a size class can put back only those.
    let default_removed: Vec<&str> = default_excluded_subviews(n)?;
    if masks.iter().any(|m| m.subviews_included.iter().any(|s| !default_removed.contains(s))) {
        return fail("a size class putting back a subview the default variation doesn't leave out is not supported by this ibtool");
    }
    let subview_classes: Vec<(Vec<(&'static str, i64)>, Vec<String>, Vec<String>)> = {
        let mut sorted: Vec<&SizeMask> = masks.iter().filter(|m| !m.subviews.is_empty() || !m.subviews_included.is_empty()).collect();
        sorted.sort_by_key(|m| class_order(&m.key));
        sorted.into_iter().map(|m| (m.traits.clone(), m.subviews_included.iter().map(|s| view_name(s)).collect(), m.subviews.iter().map(|s| view_name(s)).collect())).collect()
    };
    let subviews = (!subview_classes.is_empty() || !default_removed.is_empty()).then(|| SubviewVariation {
        all: children(subviews_holder(n), "subviews").flat_map(|s| s.children().filter(|c| c.is_element())).filter_map(|c| c.attribute("id")).map(view_name).collect(),
        default_removed: default_removed.iter().map(|s| view_name(s)).collect(),
        classes: subview_classes,
    });
    nib.varied.push(id.to_string());
    if excluded.is_empty() && classes.is_empty() && subviews.is_none() {
        return Ok(());
    }
    // The constraints the nib withholds must be the view's own.
    for c in withheld_ids.iter().filter(|c| !placeholder(c)) {
        named(c)?;
    }
    let variations = nib.variations.as_mut().expect("checked above");
    variations.push(Variation { view: name.to_string(), candidates: candidates.into_iter().map(|c| (c.1, c.2)).collect(), excluded: default, default: !excluded.is_empty(), classes, subviews });
    Ok(())
}

/// A run of constraints in the objects, (name, holding view), as excluded
/// constraints are ranked: each view's in turn, its installed constraints
/// before its excluded ones (`withheld`), with the views they lift
/// (`variation_keys`) as nameless places.
fn ranked_run<'a>(run: &[(Option<&'a String>, Option<String>)], withheld: &[String], lifted: &[&Pulled]) -> Vec<Option<&'a String>> {
    let mut holders: Vec<&Option<String>> = Vec::new();
    for (_, h) in run {
        if !holders.contains(&h) {
            holders.push(h);
        }
    }
    let mut out = Vec::new();
    for h in holders {
        for excluded in [false, true] {
            for (n, _) in run.iter().filter(|(n, hh)| hh == h && n.is_some_and(|n| withheld.contains(n)) == excluded) {
                out.extend(lifted.iter().filter(|p| p.excluded.as_ref() == *n && n.is_some()).map(|_| None));
                out.push(*n);
            }
        }
        out.extend(lifted.iter().filter(|p| Some(&p.holder) == h.as_ref() && p.excluded.is_none()).map(|_| None));
    }
    out
}

/// UIImageSymbolScale.
fn symbol_scale(scale: &str) -> Result<i64, String> {
    Ok(match scale {
        "default" => -1,
        "small" => 1,
        "medium" => 2,
        "large" => 3,
        other => return fail(format!("symbol scale {other} is not supported by this ibtool")),
    })
}

/// A preferred symbol configuration, after the image it applies to (15
/// probes): `UISymbolScale` (default -1, small 1, medium 2, large 3) when
/// given, then a point size's `UIPointSize` (a float; a system font's
/// too) and
/// `UISymbolWeight` (ultraLight 1 to black 9) when given; a text style's
/// weight, 4 unless given, and `UITextStyle`.
fn symbol_configuration(nib: &mut Nib, c: Node) -> Result<Value, String> {
    only_attributes(c, &[("key", None), ("configurationType", None), ("pointSize", None), ("scale", None), ("weight", None)])?;
    let mut values = Vec::new();
    if let Some(scale) = c.attribute("scale") {
        values.push(("UISymbolScale", Value::Int(symbol_scale(scale)?)));
    }
    const WEIGHTS: [&str; 9] = ["ultraLight", "thin", "light", "regular", "medium", "semibold", "bold", "heavy", "black"];
    let weight = match c.attribute("weight") {
        Some(w) => Some(WEIGHTS.iter().position(|x| *x == w).ok_or_else(|| format!("symbol weight {w} is not supported by this ibtool"))? as i64 + 1),
        None => None,
    };
    match c.attribute("configurationType") {
        Some("pointSize") => {
            only_children(c, &[])?;
            values.push(("UIPointSize", Value::Float(number(attr(c, "pointSize")?)? as f32)));
            values.extend(weight.map(|w| ("UISymbolWeight", Value::Int(w))));
        }
        Some("font") => {
            only_children(c, &["fontDescription"])?;
            if c.attribute("pointSize").is_some() {
                return fail("a font symbol configuration with a point size is not supported by this ibtool");
            }
            let f = child(c, "fontDescription", "fontDescription").ok_or("a font symbol configuration without a font is not supported by this ibtool")?;
            match (f.attribute("style"), f.attribute("type"), weight) {
                (Some(style), None, _) => {
                    only_attributes(f, &[("key", None), ("style", None)])?;
                    values.push(("UISymbolWeight", Value::Int(weight.unwrap_or(4))));
                    values.push(("UITextStyle", nib.string(style)));
                }
                (None, Some("system"), Some(w)) => {
                    only_attributes(f, &[("key", None), ("type", None), ("pointSize", None)])?;
                    values.push(("UIPointSize", Value::Float(number(attr(f, "pointSize")?)? as f32)));
                    values.push(("UISymbolWeight", Value::Int(w)));
                }
                _ => return fail("this font symbol configuration is not supported by this ibtool"),
            }
        }
        // A scale, a weight or both, and nothing else (seven documents).
        None => {
            only_children(c, &[])?;
            if c.attribute("pointSize").is_some() || (c.attribute("scale").is_none() && weight.is_none()) {
                return fail("a symbol configuration without a type is not supported by this ibtool, but for a scale and a weight");
            }
            values.extend(weight.map(|w| ("UISymbolWeight", Value::Int(w))));
        }
        _ => return fail("this symbol configuration type is not supported by this ibtool"),
    }
    Ok(Value::New(Object::new("UIImageSymbolConfiguration", values)))
}

/// A view nib's excluded constraints, encoded where its `objects` list them,
/// and its trait storage list (`trait_storage_list`) for the root view
/// `root_name` (`view` in the document); `holder` names the view holding a
/// constraint. Excluded constraints are ranked by their places counted from
/// 1 in the objects, with each run of constraints after the run of other
/// objects that follows it, and each view's installed constraints in a run
/// before its excluded ones (198 probes).
fn encode_variations(nib: &mut Nib, objects: &mut [Value], lifted: &[&Pulled], holder: impl Fn(&String) -> Option<String>, root_name: &str, view: Node) -> Result<Vec<Value>, String> {
    let keys = variation_keys(nib, objects, lifted, holder);
    // Excluded constraints are encoded where the objects list them.
    for o in std::mem::take(&mut nib.withheld) {
        let name = o.name.clone().expect("named");
        let at = objects.iter().position(|v| matches!(v, Value::Ref(r) if *r == name));
        let at = at.ok_or("an excluded constraint the objects don't list is not supported by this ibtool")?;
        objects[at] = Value::New(o);
    }
    let keys = VariationKeys { uncertain: uncertain_ranks(nib, view), ..keys };
    encode_variation_lists(nib, &keys, root_name, view)
}

/// What a nib's trait storage lists take from its objects: the keys its
/// size class records order their objects by (`variation_keys`), its
/// constraints' places and which of them are excluded for the device.
pub(super) struct VariationKeys {
    keys: HashMap<String, usize>,
    places: HashMap<String, usize>,
    withheld: HashSet<String>,
    /// How far off the ranks may be (`uncertain_ranks`).
    uncertain: usize,
}

/// The cells and views beside a xib's `view`, top-level in its document.
fn beside_view<'a, 'i>(view: Node<'a, 'i>) -> Vec<Node<'a, 'i>> {
    view.document()
        .descendants()
        .filter(|d| d.has_tag_name("tableViewCell") || crate::xib::BESIDE_VIEWS.contains(&d.tag_name().name()))
        .filter(|d| !view.ancestors().any(|a| a == *d) && d.parent().is_some_and(|p| p.has_tag_name("objects")))
        .collect()
}

/// How far off `variation_keys`' ranks may be in the nib of the root view
/// `view`: with other views beside a xib's or in a static table's
/// cells by up to seven (15 of 400 random sets), with visual effect views
/// by one (one of 56). A record whose order that would change is refused.
fn uncertain_ranks(nib: &Nib, view: Node) -> usize {
    let beside = nib.xib && beside_view(view).iter().any(|v| !v.has_tag_name("tableViewCell"));
    if beside || (view.has_tag_name("tableView") && children(view, "sections").next().is_some()) {
        20
    } else if view.descendants().any(is_effect_content) {
        3
    } else {
        0
    }
}

/// The keys a nib's size class records order their objects by
/// (`encode_variations`), from its `objects` before its excluded
/// constraints (`nib.withheld`) are encoded among them.
///
/// A view listed ahead of its superview's turn, in its constraint's
/// holder's (`lifted`), counts elsewhere: right before the first constraint
/// naming it when all that do are excluded, or else after the holder's
/// constraints of that run (1,500 record sets in 720 random documents, all
/// but those of `uncertain_ranks`; a table view cell's nib's ranks are
/// sometimes higher, two of 270 sets).
fn variation_keys(nib: &Nib, objects: &[Value], lifted: &[&Pulled], holder: impl Fn(&String) -> Option<String>) -> VariationKeys {
    let withheld: Vec<String> = nib.withheld.iter().map(|o| o.name.clone().expect("named")).collect();
    let listed: Vec<(Option<&String>, Option<String>)> = objects
        .iter()
        .map(|v| match v {
            Value::Ref(r) => (Some(r), holder(r)),
            _ => (None, None),
        })
        .collect();
    let listed: Vec<_> = listed.into_iter().filter(|(n, _)| !n.is_some_and(|n| lifted.iter().any(|p| &p.view == n))).collect();
    let mut places: Vec<Option<&String>> = Vec::new();
    let mut pending: &[(Option<&String>, Option<String>)] = &[];
    for run in listed.chunk_by(|a, b| a.1.is_some() == b.1.is_some()) {
        if run[0].1.is_some() {
            pending = run;
            continue;
        }
        places.extend(run.iter().map(|_| None));
        places.extend(ranked_run(pending, &withheld, lifted));
        pending = &[];
    }
    places.extend(ranked_run(pending, &withheld, lifted));
    let ranks: HashMap<String, usize> = places.iter().enumerate().filter_map(|(i, n)| n.map(|n| (n.clone(), i + 1))).collect();
    // A record's constraints go by these keys as decimal strings: an excluded
    // one's rank, any other's place in the objects counted from 1 without
    // the excluded ones (438 sets in 150 probes, views nested and not, the
    // device in and out of their size classes).
    let mut keys: HashMap<String, usize> = ranks.iter().filter(|(n, _)| withheld.contains(n)).map(|(n, r)| (n.clone(), *r)).collect();
    let mut place = 0;
    for o in objects.iter() {
        match o {
            Value::Ref(r) if withheld.contains(r) => {}
            Value::Ref(r) => {
                place += 1;
                keys.insert(r.clone(), place);
            }
            _ => place += 1,
        }
    }
    let places = objects.iter().enumerate().filter_map(|(i, o)| match o {
        Value::Ref(r) => Some((r.clone(), i)),
        _ => None,
    });
    VariationKeys { keys, places: places.collect(), withheld: withheld.into_iter().collect(), uncertain: if nib.cell { 3 } else { 0 } }
}

/// A visual effect view's content view.
fn is_effect_content(n: Node) -> bool {
    n.attribute("key") == Some("contentView") && n.parent().is_some_and(|p| p.has_tag_name("visualEffectView"))
}

/// The views right below `v` in a nib's tree: its subviews, and a visual
/// effect view's or a table view cell's content view.
fn views_below<'a, 'i>(v: Node<'a, 'i>) -> Vec<Node<'a, 'i>> {
    let mut found = Vec::new();
    for c in v.children().filter(|c| c.is_element()) {
        if v.has_tag_name("subviews") || is_effect_content(c) || c.has_tag_name("tableViewCellContentView") {
            found.push(c);
        } else {
            found.extend(views_below(c));
        }
    }
    found
}

/// The views of the tree under `v` as Xcode lists their trait storages, by
/// their ids, some of them several times: a view, then the views deeper
/// than its subviews its constraints name (either item, constraints in the
/// objects' order, each view once), again those that its installed
/// constraints name, and then its subviews, each of these with everything
/// under it. A view leaves out the ones already listed when its turn comes
/// (`seen`). A table view cell's content view names only views deeper than
/// its subviews' subviews, and lists everything under it a second time (240
/// random documents: xibs' views, cells and both beside a view, prototypes
/// and collection view cells).
fn storage_walk<'a>(keys: &VariationKeys, v: Node<'a, '_>, seen: &mut HashSet<&'a str>) -> Vec<&'a str> {
    let mut listed: Vec<&'a str> = Vec::new();
    let below = views_below(v);
    let cell = v.has_tag_name("tableViewCellContentView") || is_effect_content(v);
    let mut near: Vec<Node> = below.clone();
    if cell {
        near.extend(below.iter().flat_map(|b| views_below(*b)));
    }
    // An old-format collection view cell holds its content view's.
    let holders = [Some(v), v.parent().filter(|p| p.has_tag_name("collectionViewCell") && v.has_tag_name("view"))];
    let mut held: Vec<(usize, bool, Node)> = holders
        .into_iter()
        .flatten()
        .flat_map(|h| children(h, "constraints"))
        .flat_map(|cs| children(cs, "constraint"))
        .filter_map(|c| {
            let name = constraint_name(c).ok()?;
            Some((*keys.places.get(&name)?, keys.withheld.contains(&name), c))
        })
        .collect();
    held.sort_by_key(|h| h.0);
    let mut named: Vec<Node<'a, '_>> = Vec::new();
    if !held.is_empty() {
        let mut tree = Vec::new();
        let mut rest = below.clone();
        while let Some(b) = rest.pop() {
            rest.extend(views_below(b));
            tree.push(b);
        }
        let deep = |id: &str| tree.iter().find(|t| t.attribute("id") == Some(id)).copied().filter(|t| !near.contains(t));
        for installed_only in [false, true] {
            let from = named.len();
            for (_, _, c) in held.iter().filter(|h| !installed_only || !h.1) {
                for t in ["firstItem", "secondItem"].iter().filter_map(|k| c.attribute(*k)).filter(|i| !seen.contains(i)).filter_map(deep) {
                    if !named[from..].contains(&t) {
                        named.push(t);
                    }
                }
            }
        }
    }
    if let Some(id) = v.attribute("id") {
        listed.push(id);
        seen.insert(id);
    }
    for n in named {
        listed.extend(storage_walk(keys, n, seen));
    }
    if cell {
        for mut seen in [seen.clone(), seen.clone()] {
            for b in &below {
                listed.extend(storage_walk(keys, *b, &mut seen));
            }
        }
    } else {
        for b in below {
            listed.extend(storage_walk(keys, b, seen));
        }
    }
    listed
}

/// `encode_variations`'s trait storage lists, by `keys`.
fn encode_variation_lists(nib: &mut Nib, keys: &VariationKeys, root_name: &str, view: Node) -> Result<Vec<Value>, String> {
    // The views as `storage_walk` lists them; a table's footer view and its
    // views, then its header's, as the table lists its subviews (eight
    // probes with both).
    let mut order = Vec::new();
    let mut seen = HashSet::new();
    if view.has_tag_name("tableView") {
        order.push(root_name.to_string());
        let tops = ["tableFooterView", "tableHeaderView"].iter().filter_map(|k| view.children().find(|c| c.is_element() && c.attribute("key") == Some(*k)));
        for top in tops {
            order.extend(storage_walk(keys, top, &mut seen).into_iter().map(view_name));
        }
    } else {
        order.extend(storage_walk(keys, view, &mut seen).into_iter().map(view_name));
        // The root view's name isn't always its id's.
        if let Some(first) = order.first_mut() {
            *first = root_name.to_string();
        }
    }
    let footer = view.has_tag_name("tableView").then(|| view.children().find(|c| c.is_element() && c.attribute("key") == Some("tableFooterView"))).flatten().and_then(|f| f.attribute("id")).map(view_name);
    // A xib's cells beside its view have lists of their own, after the
    // view's, each its cell's the top-level object (a corpus xib's two), and so
    // have the views beside it (30 random xibs).
    let all = nib.variations.take().unwrap_or_default();
    let cells: Vec<Node> = if view.has_tag_name("tableView") {
        // A static table's cells have theirs too (60 random storyboards).
        children(view, "sections").flat_map(|s| s.descendants()).filter(|d| d.has_tag_name("tableViewCell")).collect()
    } else if nib.xib {
        beside_view(view)
    } else {
        Vec::new()
    };
    let mut cell_lists = Vec::new();
    let mut in_cells: Vec<String> = Vec::new();
    for cell in cells {
        let mut order = Vec::new();
        if cell.has_tag_name("tableViewCell") {
            let Some(content) = cell.children().find(|c| c.has_tag_name("tableViewCellContentView")) else { continue };
            order.push(view_name(attr(cell, "id")?));
            order.extend(storage_walk(keys, content, &mut HashSet::new()).into_iter().map(view_name));
        } else if cell.attribute("id").is_some() {
            order.extend(storage_walk(keys, cell, &mut HashSet::new()).into_iter().map(view_name));
        } else {
            continue;
        }
        let mine: Vec<Variation> = all.iter().filter(|v| order.contains(&v.view)).cloned().collect();
        if nib.attribute_variations.iter().any(|a| order.contains(&a.view)) {
            return fail("a size class variation of an attribute in a static cell, or a cell or view beside a xib's view, is not supported by this ibtool");
        }
        in_cells.extend(order.iter().cloned());
        if !mine.is_empty() {
            cell_lists.push((order[0].clone(), order, mine));
        }
    }
    nib.variations = Some(all.into_iter().filter(|v| !in_cells.contains(&v.view)).collect());
    let mut lists: Vec<Value> = trait_storage_list(nib, root_name, &order, keys, &footer.into_iter().collect::<Vec<_>>(), &[])?.into_iter().collect();
    for (cell, order, mine) in cell_lists {
        nib.variations = Some(mine);
        lists.extend(trait_storage_list(nib, &cell, &order, keys, &order, &[])?);
    }
    Ok(lists)
}

/// The trait storage list of the root view `root`, if its views' default
/// variations exclude constraints (198 probes): a `_UITraitStorageList`
/// of a `_UIRelationshipTraitStorage` per such view, in `order`
/// (`storage_walk`), for `traitStorageConstraints`, with one record for the
/// default traits (an empty `UITraitCollection`, shared) whose removed
/// objects are the excluded constraints by `ranks` compared as decimal
/// strings, and as candidates all the view's constraints in the objects'
/// order. Its descendants are the items
/// those constraints relate, but the root view, in the order they first
/// appear; a guide is its objects-list placeholder.
///
/// Every record's constraints go by `keys` as decimal strings
/// (`encode_variations`): an excluded constraint's rank, a constraint the
/// device installs by its place in the objects without the excluded ones.
/// For the views in `unsure` (a table's footer's, a xib's cells'), a set
/// whose keys cross ten is refused.
/// `unlisted`: views the nib's objects leave out (an old-format collection
/// view cell's content view), never among the descendants (a corpus
/// storyboard).
fn trait_storage_list(nib: &mut Nib, root: &str, order: &[String], keys: &VariationKeys, unsure: &[String], unlisted: &[String]) -> Result<Option<Value>, String> {
    let variations = nib.variations.take().unwrap_or_default();
    let mut attributes = std::mem::take(&mut nib.attribute_variations);
    let named = std::mem::take(&mut nib.named_colors);
    // A runtime nib's named colour (`runtime_nibs`): a
    // `_UIColorAttributeTraitStorage` of its view, key path, no records
    // and the colour, its descendants but the root view (a corpus xib);
    // several, or beside variations, aren't established.
    if !named.is_empty() {
        if named.len() > 1 || !variations.is_empty() || !attributes.is_empty() {
            return fail("several named colours, or one beside size class variations, deploying before iOS 13 are not supported by this ibtool");
        }
        let (view, key_path, key) = &named[0];
        let records = nib.array("NSMutableArray", Vec::new());
        let color = nib.existing(key).ok_or("a named colour's object")?;
        let storage = Value::New(Object::new("_UIColorAttributeTraitStorage", vec![
            ("UIObject", reference(view.clone())),
            ("UIKeyPath", nib.string(key_path)),
            ("UIRecords", records),
            ("UINamedColor", color),
        ]));
        let storages = nib.array("NSArray", vec![storage]);
        let descendants = nib.set("NSSet", if view == root { Vec::new() } else { vec![reference(view.clone())] })?;
        return Ok(Some(Value::New(Object::new("_UITraitStorageList", vec![("UITopLevelObject", reference(root.to_string())), ("UITraitStorages", storages), ("UIDescendants", descendants)]))));
    }
    if variations.is_empty() && attributes.is_empty() {
        return Ok(None);
    }
    // Attributes' storages: one per view, in the document's order (three
    // corpus documents); beside constraints' or the root view's, or several
    // of one view, their order isn't established.
    // A constraint's constant: an `encodedConstant` storage, twice, its
    // descendants the constraint (a corpus storyboard); several, or beside
    // other variations, aren't established.
    if attributes.iter().any(|a| a.constants.is_some()) {
        if attributes.len() > 1 || !variations.is_empty() {
            return fail("size class variations of several constraints' constants, or beside other variations, are not supported by this ibtool");
        }
        let a = attributes.remove(0);
        let (classes, default) = a.constants.expect("checked");
        let constant = |n: f64| Value::New(Object::new("_NSLayoutConstraintConstant", vec![("UISymbolicConstant", Value::Nil), ("UINumericConstant", Value::Double(n))]));
        let mut storages = Vec::new();
        for _ in 0..2 {
            let mut records = Vec::new();
            for (traits, n) in &classes {
                let traits = Object::new("UITraitCollection", traits.iter().map(|(k, v)| (*k, Value::Int(*v))).collect());
                records.push(Value::New(Object::new("_UIAttributeTraitStorageRecord", vec![("UITraitCollection", Value::New(traits)), ("UIValue", constant(*n))])));
            }
            let traits = nib.shared("default traits".into(), || Object::new("UITraitCollection", Vec::new()));
            records.push(Value::New(Object::new("_UIAttributeTraitStorageRecord", vec![("UITraitCollection", traits), ("UIValue", constant(default))])));
            let records = nib.array("NSMutableArray", records);
            storages.push(Value::New(Object::new("_UIAttributeTraitStorage", vec![
                ("UIObject", reference(a.view.clone())),
                ("UIKeyPath", nib.string(a.key_path)),
                ("UIRecords", records),
            ])));
        }
        let storages = nib.array("NSArray", storages);
        let descendants = nib.set("NSSet", vec![reference(a.view)])?;
        return Ok(Some(Value::New(Object::new("_UITraitStorageList", vec![("UITopLevelObject", reference(root.to_string())), ("UITraitStorages", storages), ("UIDescendants", descendants)]))));
    }
    if !attributes.is_empty() {
        if !variations.is_empty() {
            return fail("size class variations of attributes beside variations of constraints are not supported by this ibtool");
        }
        let place = |v: &AttributeVariation| order.iter().position(|o| *o == v.view);
        if attributes.iter().any(|a| place(a).is_none() || a.view == root) {
            return fail("a size class variation of the root view or a view outside it is not supported by this ibtool");
        }
        attributes.sort_by_key(place);
        if attributes.windows(2).any(|w| w[0].view == w[1].view) {
            return fail("size class variations of several attributes of a view are not supported by this ibtool");
        }
        let mut storages = Vec::new();
        let mut descendants = Vec::new();
        for a in attributes {
            let mut records = Vec::new();
            for (traits, value) in a.records {
                let traits = Object::new("UITraitCollection", traits.into_iter().map(|(k, v)| (k, Value::Int(v))).collect());
                records.push(Value::New(Object::new("_UIAttributeTraitStorageRecord", vec![("UITraitCollection", Value::New(traits)), ("UIValue", value)])));
            }
            let traits = nib.shared("default traits".into(), || Object::new("UITraitCollection", Vec::new()));
            records.push(Value::New(Object::new("_UIAttributeTraitStorageRecord", vec![("UITraitCollection", traits), ("UIValue", a.default)])));
            let records = nib.array("NSMutableArray", records);
            storages.push(Value::New(Object::new("_UIAttributeTraitStorage", vec![
                ("UIObject", reference(a.view.clone())),
                ("UIKeyPath", nib.string(a.key_path)),
                ("UIRecords", records),
            ])));
            descendants.push(reference(a.view));
        }
        let storages = nib.array("NSArray", storages);
        let descendants = nib.set("NSSet", descendants)?;
        return Ok(Some(Value::New(Object::new("_UITraitStorageList", vec![("UITopLevelObject", reference(root.to_string())), ("UITraitStorages", storages), ("UIDescendants", descendants)]))));
    }
    let place = |v: &Variation| order.iter().position(|o| *o == v.view);
    if variations.iter().any(|v| place(v).is_none()) {
        return fail("a variation of a view outside the root view is not supported by this ibtool");
    }
    let mut storages = Vec::new();
    let mut descendants: Vec<String> = Vec::new();
    // A record's traits: the default's shared, a size class's its own. Its
    // objects go by their keys as decimal strings, which is Xcode's order
    // mostly: it is the sets' hash order, which follows ids Interface
    // Builder assigns internally (24 random probes break it).
    let record = |nib: &mut Nib, traits: Option<&Vec<(&'static str, i64)>>, added: &[String], removed: &[String]| -> Result<Value, String> {
        let traits = match traits {
            None => nib.shared("default traits".into(), || Object::new("UITraitCollection", Vec::new())),
            Some(t) => Value::New(Object::new("UITraitCollection", t.iter().map(|(k, v)| (*k, Value::Int(*v))).collect())),
        };
        let sorted = |names: &[String]| -> Result<Vec<Value>, String> {
            let mut names: Vec<&String> = names.iter().collect();
            if names.iter().any(|c| !keys.keys.contains_key(*c)) {
                return fail("size class records of constraints whose holder isn't in the nib's objects are not supported by this ibtool");
            }
            let mut shifted = names.clone();
            names.sort_by_key(|c| keys.keys.get(*c).map(usize::to_string));
            for off in 0..=2 * keys.uncertain {
                let key = |c: &String| keys.keys.get(c).map(|&k| if keys.withheld.contains(c) { (k + off).saturating_sub(keys.uncertain) } else { k }.to_string());
                shifted.sort_by_key(|c| key(c));
                if shifted != names {
                    return fail("size class records whose constraints' order isn't certain (views beside a xib's view, a visual effect view, or in a table view cell) are not supported by this ibtool");
                }
            }
            Ok(names.into_iter().map(|c| reference(c.clone())).collect::<Vec<Value>>())
        };
        let (added, removed) = (sorted(added)?, sorted(removed)?);
        let added = nib.set("NSSet", added)?;
        let removed = nib.set("NSSet", removed)?;
        Ok(Value::New(Object::new("_UIRelationshipTraitStorageRecord", vec![("UITraitCollection", traits), ("UIAddedObjects", added), ("UIRemovedObjects", removed)])))
    };
    for v in order.iter().flat_map(|o| variations.iter().filter(move |v| v.view == *o)) {
        // A table footer's constraints' ranks, and those of a xib's cell
        // beside its view, are established only where their decimal strings
        // and numbers agree (100 probes of a header's and footer's
        // variations, 40 of xib cells': crossing ten, three differed).
        if unsure.contains(&v.view) {
            let crossing = |set: &[String]| {
                let r: Vec<usize> = set.iter().filter_map(|c| keys.keys.get(c).copied()).collect();
                r.iter().any(|&a| a < 10) && r.iter().any(|&b| b >= 10)
            };
            if crossing(&v.excluded) || v.classes.iter().any(|(_, a, r)| crossing(a) || crossing(r)) {
                return fail("a table footer's, or a xib's cell's, size class record whose constraints' ranks cross ten is not supported by this ibtool");
            }
        }
        // The view itself among the descendants first, but the root (a
        // corpus storyboard's prototype's content view).
        if v.subviews.as_ref().is_some_and(|sv| sv.default_removed.is_empty()) && v.view != root && !descendants.contains(&v.view) {
            descendants.push(v.view.clone());
        }
        // Its subviews' storage first (four probes and a corpus
        // storyboard).
        if let Some(sv) = &v.subviews {
            // Its subviews are among the descendants, but not when its
            // default variation leaves some out: then only the constraints'
            // items are (three probes).
            if sv.default_removed.is_empty() {
                for s in &sv.all {
                    if !descendants.contains(s) {
                        descendants.push(s.clone());
                    }
                }
            }
            // The default's record first when it leaves subviews out (a
            // corpus storyboard), then the size classes'.
            let mut records = Vec::new();
            if !sv.default_removed.is_empty() {
                records.push(record(nib, None, &[], &sv.default_removed)?);
            }
            for (traits, added, removed) in &sv.classes {
                records.push(record(nib, Some(traits), added, removed)?);
            }
            let records = nib.array("NSMutableArray", records);
            let candidates = nib.set("NSOrderedSet", sv.all.iter().map(|s| reference(s.clone())).collect())?;
            storages.push(Value::New(Object::new("_UIRelationshipTraitStorage", vec![
                ("UIObject", reference(v.view.clone())),
                ("UIKeyPath", nib.string("traitStorageSubviews")),
                ("UIRecords", records),
                ("UIRelationshipCandidates", candidates),
            ])));
        }
        if !v.default && v.classes.is_empty() {
            continue;
        }
        for (_, items) in &v.candidates {
            for item in items {
                if item != root && !descendants.contains(item) && !unlisted.contains(item) {
                    descendants.push(item.clone());
                }
            }
        }
        let mut records = Vec::new();
        if v.default {
            let removed: Vec<String> = v.candidates.iter().map(|c| c.0.clone()).filter(|c| v.excluded.contains(c)).collect();
            records.push(record(nib, None, &[], &removed)?);
        }
        for (traits, added, removed) in &v.classes {
            records.push(record(nib, Some(traits), added, removed)?);
        }
        let records = nib.array("NSMutableArray", records);
        let candidates = nib.set("NSOrderedSet", v.candidates.iter().map(|c| reference(c.0.clone())).collect())?;
        storages.push(Value::New(Object::new("_UIRelationshipTraitStorage", vec![
            ("UIObject", reference(v.view.clone())),
            ("UIKeyPath", nib.string("traitStorageConstraints")),
            ("UIRecords", records),
            ("UIRelationshipCandidates", candidates),
        ])));
    }
    let storages = nib.array("NSArray", storages);
    let descendants = nib.set("NSSet", descendants.into_iter().map(reference).collect())?;
    Ok(Some(Value::New(Object::new("_UITraitStorageList", vec![("UITopLevelObject", reference(root.to_string())), ("UITraitStorages", storages), ("UIDescendants", descendants)]))))
}

/// The constraints a subview holds: on its own size, width before height
/// whatever the document's order and each dimension's constant before its
/// aspect ratio; then, for a container, those between it
/// and its subviews or among them, ordered as a root view's are.
fn own_constraints(nib: &mut Nib, scene: &mut Scene, n: Node, name: &str) -> Result<Option<Value>, String> {
    held_constraints(nib, scene, n, n, name, name)
}

/// The constraints `n` holds, compiled as those of the view `name` whose
/// subviews are `container`'s: an old-format collection view cell holds
/// those of the content view Xcode makes for it.
/// `varied`: the name the view's variation is recorded under (an
/// old-format collection view cell's, holding its content view's
/// constraints and masks).
fn held_constraints(nib: &mut Nib, scene: &mut Scene, n: Node, container: Node, name: &str, varied: &str) -> Result<Option<Value>, String> {
    let id = attr(n, "id")?;
    // Its aspect ratios its superview holds are its own, as Xcode moves them
    // (one probe).
    let superview = n.parent().filter(|p| p.has_tag_name("subviews")).and_then(|p| p.parent());
    let held: Vec<Node> = superview
        .into_iter()
        .flat_map(|v| children(v, "constraints"))
        .flat_map(|cs| children(cs, "constraint"))
        .filter(|c| c.attribute("firstItem") == Some(id) && c.attribute("secondItem") == Some(id))
        .collect();
    // A table view cell's between its content view and that one's subviews
    // are the content view's (a corpus xib).
    let held: Vec<Node> = if n.has_tag_name("tableViewCellContentView") {
        n.parent().into_iter().flat_map(|cell| children(cell, "constraints")).flat_map(|cs| children(cs, "constraint")).filter(|c| table::content_holds(*c, n)).collect()
    } else {
        held
    };
    let content = child(n, "tableViewCellContentView", "contentView").filter(|_| n.has_tag_name("tableViewCell"));
    let own: Vec<Node> = children(n, "constraints").flat_map(|cs| children(cs, "constraint")).filter(|c| !content.is_some_and(|v| table::content_holds(*c, v))).collect();
    let excluded = excluded_constraints(n)?;
    let withheld_ids = device_withheld(nib, n, &excluded)?;
    if own.is_empty() && held.is_empty() {
        record_variation(nib, n, varied, &excluded, Vec::new())?;
        return Ok(None);
    }
    for cs in children(n, "constraints") {
        only_children(cs, &["constraint"])?;
    }
    // A table view cell's one subview is its content view, and the views its
    // constraints name are that one's (`table::cell_constraints`).
    let table_cell = container.has_tag_name("tableViewCell");
    let direct: Vec<Node> = if table_cell {
        children(container, "tableViewCellContentView").collect()
    } else {
        children(container, "subviews").flat_map(|s| s.children().filter(|c| c.is_element())).collect()
    };
    let mut sizes = Vec::new();
    let mut others: Vec<((f64, f64), (&str, u8, [usize; 4]), Node, &str, &str)> = Vec::new();
    for c in own.into_iter().chain(held) {
        only_attributes(c, &[
            ("firstItem", None), ("firstAttribute", None), ("relation", None), ("secondItem", None), ("secondAttribute", None), ("multiplier", None),
            ("constant", None), ("symbolic", Some("YES")), ("priority", None), ("identifier", None), ("placeholder", Some("YES")), ("type", None), ("id", None),
        ])?;
        // A placeholder constraint is removed at build time, though its view
        // still doesn't translate its mask.
        if c.attribute("placeholder").is_some() {
            continue;
        }
        let first = c.attribute("firstItem").unwrap_or(id);
        let a = attr(c, "firstAttribute")?;
        let Some(second) = c.attribute("secondItem") else {
            if first != id || c.attribute("secondAttribute").is_some() || c.attribute("multiplier").is_some() {
                return fail("a subview's constraint without a second item on another view is not supported by this ibtool");
            }
            let rank = 2 * ["width", "height"].iter().position(|x| *x == a).ok_or_else(|| format!("a subview's own constraint on {a} is not supported by this ibtool"))?;
            // Two on one dimension go by priority, lowest first, then
            // relation (less than or equal, greater than or equal, then
            // equal: five probes), then id.
            sizes.push((rank, c));
            continue;
        };
        if first == second {
            // A subview's own aspect ratio is that subview's (above).
            if first != id && direct.iter().any(|v| v.attribute("id") == Some(first)) && matches!((a, attr(c, "secondAttribute")?), ("width", "height") | ("height", "width")) {
                continue;
            }
            // An aspect ratio: after the constant on its dimension.
            let rank = match (first == id, a, attr(c, "secondAttribute")?) {
                (true, "width", "height") => 1,
                (true, "height", "width") => 3,
                _ => return fail("a constraint between an item and itself other than its own aspect ratio is not supported by this ibtool"),
            };
            // Two on one dimension go by id (three probes).
            sizes.push((rank, c));
            continue;
        }
        // A scroll view's own guide as the second item, ordered as a
        // sibling (three probes).
        let own_guide = |item: &str| scene.scroll_guides.iter().any(|g| g.0 == item && g.2 == name) || scene.safe_areas.iter().any(|g| g.0 == item && g.1 == name);
        // A second item deeper than its subviews, in plain, stack or scroll
        // views, as the root view's (eight probes), in a controller's view.
        let deeper = |item: &str| {
            !direct.iter().any(|v| v.attribute("id") == Some(item))
                && container.descendants().find(|d| d.is_element() && d.attribute("id") == Some(item)).is_some_and(|leaf| {
                    leaf.parent().is_some_and(|p| p.has_tag_name("subviews"))
                        && leaf.ancestors().skip(1).take_while(|a| *a != container).filter(|a| !a.has_tag_name("subviews")).all(|a| matches!(a.tag_name().name(), "view" | "stackView" | "scrollView") || (table_cell && a.has_tag_name("tableViewCellContentView")))
                })
        };
        // A cell's own safe-area guide as the second item is ranked so too
        // (an old-format collection view's: five probes and a corpus xib; a
        // table's: 12 probes); as the first, as a sibling.
        let cell_guide = (n != container || table_cell) && scene.safe_areas.iter().any(|g| g.0 == second && g.1 == name);
        // So is one from a deeper view to a view beside the one it is in (two documents of our own).
        let nested = (second != id && (deeper(second) || cell_guide || (first != id && deeper(first)))).then(|| view_depth(container, second));
        // An item deeper than its subviews with the view itself, as the root
        // view's: grouped by its place in the view (a corpus storyboard and
        // eight probes).
        let with_deeper = deeper(first) || deeper(second);
        let nested_second = nested.is_some();
        let key = constraint_key(id, first, a, second, attr(c, "secondAttribute")?, nested)?;
        // Its own safe-area guide, either item, counts as at the origin, as
        // the root view's (two probes).
        let own_safe_area = |item: &str| scene.safe_areas.iter().any(|g| g.0 == item && g.1 == name);
        for item in [first, second] {
            if item != id && !direct.iter().any(|v| v.attribute("id") == Some(item)) && !own_guide(item) && !own_safe_area(item) && !(item == second && nested_second) && !with_deeper {
                return fail(format!("a subview's constraints on {item} are not supported by this ibtool"));
            }
        }
        let f = if own_safe_area(key.0) || own_guide(key.0) {
            Frame { x: 0.0, y: 0.0, w: 0.0, h: 0.0 }
        } else if with_deeper {
            nested_origin(container, key.0)?
        } else {
            let v = direct.iter().find(|v| v.attribute("id") == Some(key.0)).ok_or_else(|| format!("a subview's constraints on {} are not supported by this ibtool", key.0))?;
            subview_frame(*v)?
        };
        others.push(((f.x * f.x + f.y * f.y, f.x), key, c, first, second));
    }
    let relation = |c: Node| match c.attribute("relation") {
        Some("lessThanOrEqual") => 0,
        Some("greaterThanOrEqual") => 1,
        _ => 2,
    };
    let priority = |c: Node| c.attribute("priority").map_or(Ok(1000.0), str::parse::<f64>).map_err(|_| "a constraint's priority is not a number");
    for (_, c) in &sizes {
        priority(*c)?;
    }
    sizes.sort_by(|a, b| a.0.cmp(&b.0).then(priority(a.1).unwrap().total_cmp(&priority(b.1).unwrap())).then(relation(a.1).cmp(&relation(b.1))).then(a.1.attribute("id").map(id_order).cmp(&b.1.attribute("id").map(id_order))));
    others.sort_by(|a, b| a.0 .0.total_cmp(&b.0 .0).then(a.0 .1.total_cmp(&b.0 .1)).then(constraint_order(&a.1, &b.1)));
    // The view's own safe-area guide measures as an empty rectangle at its
    // origin, as the root view's does (a corpus storyboard).
    let own_guides: Vec<(&str, Frame)> = scene.safe_areas.iter().filter(|g| g.1 == name)
        .map(|g| (g.0.as_str(), Frame { x: 0.0, y: 0.0, w: 0.0, h: 0.0 })).collect();
    order_ties(&mut others, |o| (o.1, o.2), &direct, &own_guides)?;
    // The views deeper than its subviews they name, either item, for the
    // objects' turn of its constraints.
    let deep = |item: &str| item != id && !direct.iter().any(|v| v.attribute("id") == Some(item)) && container.descendants().any(|d| d.is_element() && d.attribute("id") == Some(item) && d.parent().is_some_and(|p| p.has_tag_name("subviews")));
    for (_, _, c, first, second) in &others {
        for item in [*first, *second].into_iter().filter(|i| !table_cell && deep(i)) {
            let view = view_name(item);
            let excluded = if c.attribute("id").is_some_and(|c| withheld_ids.contains(&c)) { Some(constraint_name(*c)?) } else { None };
            match scene.held_pulled.iter_mut().find(|p| p.holder == name && p.view == view) {
                Some(p) if excluded.is_none() => p.excluded = None,
                Some(_) => {}
                None => scene.held_pulled.push(Pulled { holder: name.to_string(), view, excluded }),
            }
        }
    }
    let mut values = Vec::new();
    let item = |i: &str| if i == id && n != container { reference(name.to_string()) } else { reference(view_name(i)) };
    let item_name = |i: &str| if i == id { name.to_string() } else { view_name(i) };
    let mut made = Vec::new();
    let mut candidates = Vec::new();
    for (rank, c) in sizes {
        let second = (rank % 2 == 1).then(|| reference(name.to_string()));
        made.push((c, document_constraint(nib, c, reference(name.to_string()), second)?));
        candidates.push((c, constraint_name(c)?, vec![name.to_string()]));
    }
    for (_, _, c, first, second) in others {
        if !excluded.is_empty() && scene.scroll_guides.iter().any(|g| (g.0 == first || g.0 == second) && g.2 == name) {
            return fail("a variation of a scroll view's constraints on its own guides is not supported by this ibtool");
        }
        candidates.push((c, constraint_name(c)?, vec![item_name(first), item_name(second)]));
        // Its own safe-area guide, defined where a constraint first uses it.
        let guide_name = format!("{name} safe area guide");
        let safe_area_item = |nib: &mut Nib, scene: &mut Scene, item: &str| -> Option<Value> {
            if !scene.safe_areas.iter().any(|g| g.0 == item && g.1 == name) {
                return None;
            }
            if scene.layout_guides.iter().any(|g| g.0 == *name) {
                return Some(reference(guide_name.clone()));
            }
            scene.layout_guides.push((name.to_string(), reference(guide_name.clone())));
            Some(named_safe_area_guide(nib, name, &guide_name))
        };
        let mut value = |i: &str| match (safe_area_item(nib, scene, i), scene.scroll_guides.iter().find(|g| g.0 == i && g.2 == name).cloned()) {
            (Some(v), _) => v,
            (None, Some((guide, _, _))) if scene.defined_guides.contains(&guide) => reference(format!("scroll guide {guide}")),
            (None, Some((guide, identifier, owner))) => {
                scene.defined_guides.push(guide.clone());
                scroll_guide(nib, &guide, identifier, &owner)
            }
            (None, None) => item(i),
        };
        let (first_value, second) = (value(first), value(second));
        made.push((c, document_constraint(nib, c, first_value, Some(second))?));
    }
    for (c, m) in made {
        let constraint_name = constraint_name(c)?;
        // Its constant for a size class (a corpus storyboard), when the
        // device doesn't have it (archived as the default).
        let mut classes = Vec::new();
        for v in children(c, "variation") {
            only_attributes(v, &[("key", None), ("constant", None)])?;
            only_children(v, &[])?;
            let traits = size_class_traits(attr(v, "key")?)?;
            if traits_hold(&traits, device_size_classes(nib, c)?) {
                return fail("a constraint's constant for the device's size class is not supported by this ibtool");
            }
            classes.push((traits, number(attr(v, "constant")?)?));
        }
        if !classes.is_empty() {
            if nib.variations.is_none() || classes.len() > 1 || c.attribute("symbolic").is_some() {
                return fail("a constraint's constant for several size classes, or outside a controller's own view, is not supported by this ibtool");
            }
            let default = number(c.attribute("constant").unwrap_or("0"))?;
            nib.attribute_variations.push(AttributeVariation { view: constraint_name.clone(), key_path: "encodedConstant", records: Vec::new(), default: Value::Nil, constants: Some((classes, default)) });
            nib.varied.push(attr(c, "id")?.to_string());
        }
        scene.own_constraints.push((name.to_string(), constraint_name.clone()));
        let Value::New(o) = m else { unreachable!() };
        if withheld_ids.contains(&attr(c, "id")?) {
            nib.withheld.push(o.named(constraint_name));
        } else {
            values.push(Value::New(o.named(constraint_name)));
        }
    }
    record_variation(nib, n, varied, &excluded, candidates)?;
    // An empty list writes nothing (one corpus storyboard).
    if values.is_empty() {
        return Ok(None);
    }
    Ok(Some(nib.array("NSMutableArray", values)))
}

/// A scroll view's content or frame layout guide (`identifier`), defined
/// where a constraint first uses it: owned and locked by the scroll view, not
/// archived, and its system constraints to the scroll view (the content
/// guide's minimum x and y, the frame guide's those and its width and
/// height), each named after the guide and attribute (one probe).
fn scroll_guide(nib: &mut Nib, id: &str, identifier: &str, owner: &str) -> Value {
    let name = format!("scroll guide {id}");
    let attributes: &[(i64, &str)] = if identifier.ends_with("contentLayoutGuide") { &[(1, "minX"), (3, "minY")] } else { &[(1, "minX"), (3, "minY"), (7, "width"), (8, "height")] };
    let identifier_value = nib.string(identifier);
    let mut system = Vec::new();
    for (attribute, label) in attributes {
        let label = nib.string(&format!("{identifier}-{label}"));
        system.push(Value::New(Object::new("NSLayoutConstraint", vec![
            ("NSFirstItem", reference(name.clone())),
            ("NSFirstAttributeV2", Value::Int(*attribute)),
            ("NSFirstAttribute", Value::Int(*attribute)),
            ("NSSecondItem", reference(owner.to_string())),
            ("NSSecondAttributeV2", Value::Int(*attribute)),
            ("NSSecondAttribute", Value::Int(*attribute)),
            ("NSShouldBeArchived", Value::Bool(false)),
            ("NSLayoutIdentifier", label),
        ])));
    }
    let system = nib.array("NSArray", system);
    let class = if identifier.ends_with("contentLayoutGuide") { "_UIScrollViewLayoutGuide" } else { "UILayoutGuide" };
    let guide = Object::new(class, vec![
        ("UILayoutGuideOwningView", reference(owner.to_string())),
        ("UILayoutGuideIdentifier", identifier_value),
        ("UILayoutGuideOwningViewIsLocked", Value::Bool(true)),
        ("UILayoutGuideShouldBeArchived", Value::Bool(false)),
        ("UILayoutGuideAllowsNegativeDimensions", Value::Bool(false)),
        ("UILayoutGuideSystemConstraints", system),
    ]);
    Value::New(guide.named(name))
}

fn subview(nib: &mut Nib, scene: &mut Scene, n: Node) -> Result<Value, String> {
    let f = subview_frame(n)?;
    placed_subview(nib, scene, n, f)
}

/// A subview where its superview lays it out.
fn placed_subview(nib: &mut Nib, scene: &mut Scene, n: Node, f: Frame) -> Result<Value, String> {
    let id = attr(n, "id")?;
    let name = view_name(id);
    scene.subviews.push((scene.parent.clone(), name.clone()));
    let mut values = Vec::new();
    geometry(&mut values, &f);
    let object = match n.tag_name().name() {
        "label" => {
            only_attributes(n, &[
                ("opaque", Some("NO")), ("clipsSubviews", Some("YES")), ("userInteractionEnabled", Some("NO")), ("multipleTouchEnabled", Some("YES")),
                ("contentMode", None), ("insetsLayoutMarginsFromSafeArea", Some("NO")), ("layoutMarginsFollowReadableWidth", Some("YES")), ("preservesSuperviewLayoutMargins", Some("YES")), ("alpha", None), ("hidden", Some("YES")), ("tag", None),
                ("restorationIdentifier", None), ("horizontalCompressionResistancePriority", None), ("verticalCompressionResistancePriority", None),
                ("adjustsFontForContentSizeCategory", Some("YES")), ("preferredMaxLayoutWidth", None),
                ("fixedFrame", Some("YES")), ("horizontalHuggingPriority", None), ("verticalHuggingPriority", None), ("text", None), ("textAlignment", None),
                ("lineBreakMode", None), ("numberOfLines", None), ("baselineAdjustment", None),
                ("adjustsFontSizeToFit", Some("NO")), ("minimumFontSize", None), ("minimumScaleFactor", None),
                ("adjustsLetterSpacingToFitWidth", Some("YES")), ("translatesAutoresizingMaskIntoConstraints", Some("NO")), ("customClass", None),
                ("customModule", None), ("customModuleProvider", None), ("id", None), ("enabled", Some("NO")),
                // Its placeholder intrinsic size is Interface Builder's
                // alone, as a view's (six documents).
                ("placeholderIntrinsicWidth", None), ("placeholderIntrinsicHeight", None),
            ])?;
            only_children(n, &[
                "rect", "autoresizingMask", "fontDescription", "nil", "color", "constraints", "connections", "string", "userDefinedRuntimeAttributes",
                "accessibility", "size",
            ])?;
            let pairs = runtime_attributes(nib, n, &name)?;
            scene.pairs.extend(pairs.into_iter().map(|p| (name.clone(), p)));
            accessibility(nib, scene, n, &name)?;
            view_connections(scene, n, &name)?;
            let highlighted = match (child(n, "nil", "highlightedColor"), child(n, "color", "highlightedColor")) {
                (Some(_), None) => None,
                (None, Some(c)) => Some(c),
                _ => return fail("a label needs one highlighted colour or nil"),
            };
            // No text colour at all is a declared labelColor; a nil one is
            // the default.
            let (text_color, declared_color) = match (child(n, "color", "textColor"), child(n, "nil", "textColor")) {
                (Some(c), None) => (Some(c), true),
                (None, Some(_)) => (None, false),
                (None, None) => (None, true),
                _ => return fail("a label needs one text colour or nil"),
            };
            // Its colours: text, highlighted and background, the background
            // before `UIDeepDrawRect` (one corpus storyboard).
            if let Some(c) = children(n, "color").find(|c| !matches!(c.attribute("key"), Some("textColor" | "highlightedColor" | "backgroundColor" | "shadowColor" | "tintColor"))) {
                return fail(format!("a label's {} colour is not supported by this ibtool", c.attribute("key").unwrap_or("unkeyed")));
            }
            if let Some(c) = child(n, "color", "backgroundColor") {
                values.push(("UIBackgroundColor", color(nib, c)?));
            }
            values.push(("UIDeepDrawRect", Value::Bool(true)));
            // An opaque label, which older documents have (one probe).
            if n.attribute("opaque").is_none() {
                values.push(("UIOpaque", Value::Bool(true)));
            }
            hidden_and_tag(&mut values, n)?;
            if n.attribute("userInteractionEnabled").is_some() {
                values.push(("UIUserInteractionDisabled", Value::Bool(true)));
            }
            if n.attribute("multipleTouchEnabled").is_some() {
                values.push(("UIMultipleTouchEnabled", Value::Bool(true)));
            }
            values.push(("UIAutoresizeSubviews", Value::Bool(true)));
            // An empty mask is left out.
            let mask = document_mask(nib, scene, n)?;
            if mask != 0 {
                values.push(("UIAutoresizingMask", Value::Int(mask)));
            }
            alpha(&mut values, n)?;
            let mode = content_mode(n.attribute("contentMode").unwrap_or("left"))?;
            if mode != 0 {
                values.push(("UIContentMode", Value::Int(mode)));
            }
            // Its tint colour after its content mode (a corpus storyboard);
            // beside clipping it isn't established.
            if let Some(c) = child(n, "color", "tintColor") {
                if n.attribute("clipsSubviews").is_some() {
                    return fail("a clipping label with a tint colour is not supported by this ibtool");
                }
                values.push(("UITintColor", color(nib, c)?));
            }
            if n.attribute("clipsSubviews").is_some() {
                values.push(("UIClipsToBounds", Value::Bool(true)));
            }
            if does_not_translate(scene, n) {
                values.push(("UIViewDoesNotTranslateAutoresizingMaskIntoConstraints", Value::Bool(true)));
            }
            if let Some(own) = own_constraints(nib, scene, n, &name)? {
                values.push(("UIViewAutolayoutConstraints", own));
            }
            // A label in a cell's style has no hugging priorities.
            given_hugging(nib, &mut values, n);
            // Compression resistance, each 750 unless given.
            let resistance = (n.attribute("horizontalCompressionResistancePriority"), n.attribute("verticalCompressionResistancePriority"));
            if resistance != (None, None) {
                let (h, v) = (resistance.0.unwrap_or("750"), resistance.1.unwrap_or("750"));
                values.push(("UIViewContentCompressionResistancePriority", nib.string(&format!("{{{h}, {v}}}"))));
            }
            margins(&mut values, n)?;
            restoration_identifier(nib, &mut values, n);
            values.push(("UIViewSemanticContentAttribute", Value::Int(0)));
            nib.large_content(&mut values);
            // Long text is a <string> rather than an attribute.
            let text = match (n.attribute("text"), child(n, "string", "text")) {
                (Some(t), None) => t,
                (None, Some(s)) => {
                    only_children(s, &[])?;
                    s.text().unwrap_or("")
                }
                _ => return fail("a label needs one text for this ibtool"),
            };
            values.push(("UIText", nib.text(id, "text", text)));
            if n.attribute("adjustsFontForContentSizeCategory").is_some() {
                values.push(("UIAdjustsFontForContentSizeCategory", Value::Bool(true)));
            }
            // A font for a size class (a corpus xib), archived when the
            // device has it (as a stack view's axis).
            let default_font = child(n, "fontDescription", "fontDescription");
            let mut archived_font = default_font;
            let mut records = Vec::new();
            for v in children(n, "variation").filter(|v| v.attribute("key") != Some("default")) {
                let f = child(v, "fontDescription", "fontDescription").ok_or("a label's variation other than its font is not supported by this ibtool")?;
                let traits = size_class_traits(attr(v, "key")?)?;
                if traits_hold(&traits, device_size_classes(nib, n)?) {
                    archived_font = Some(f);
                }
                records.push((traits, f));
            }
            values.push(("UIFont", font(nib, archived_font, None)?));
            if !records.is_empty() {
                let records = records.into_iter().map(|(t, f)| Ok((t, font(nib, Some(f), None)?))).collect::<Result<Vec<_>, String>>()?;
                let default = font(nib, default_font, None)?;
                record_attribute_variation(nib, id, &name, "font", records, default)?;
            }
            // A declared text colour, even labelColor, stays as it is when
            // the trait collection changes.
            let text_color = match text_color {
                Some(c) => color(nib, c)?,
                None => nib.system_color("labelColor", &SystemColor::Gray([0.0, 1.0]))?,
            };
            values.push(("UITextColor", text_color));
            if let Some(c) = highlighted {
                values.push(("UIHighlightedColor", color(nib, c)?));
            }
            // A shadow colour, then its offset, (0, -1) unless given (two
            // probes).
            if let Some(c) = child(n, "color", "shadowColor") {
                values.push(("UIShadowColor", color(nib, c)?));
            }
            let offset = match children(n, "size").next() {
                None => [0.0, -1.0],
                Some(sz) if sz.attribute("key") == Some("shadowOffset") => [number(attr(sz, "width")?)?, number(attr(sz, "height")?)?],
                Some(_) => return fail("a label's sizes other than its shadow offset are not supported by this ibtool"),
            };
            values.push(("UIShadowOffset", doubles(&offset)));
            if let Some(lines) = n.attribute("numberOfLines") {
                values.push(("UINumberOfLines", Value::Int(lines.parse().map_err(|_| format!("not a number: {lines}"))?)));
            }
            // Older documents leave the baseline adjustment out, which is
            // aligning centres (one corpus storyboard).
            match n.attribute("baselineAdjustment") {
                Some("alignBaselines") => {}
                None => values.push(("UIBaselineAdjustment", Value::Int(1))),
                // Four documents.
                Some("none") => values.push(("UIBaselineAdjustment", Value::Int(2))),
                Some(other) => return fail(format!("baselineAdjustment=\"{other}\" on <label> is not supported by this ibtool")),
            }
            // Tail truncation, the default, is left out.
            let line_break = match attr(n, "lineBreakMode")? {
                "wordWrap" => Some(0),
                "characterWrap" => Some(1),
                "clip" => Some(2),
                "headTruncation" => Some(3),
                "tailTruncation" => None,
                "middleTruncation" => Some(5),
                other => return fail(format!("lineBreakMode=\"{other}\" on <label> is not supported by this ibtool")),
            };
            let minimum = minimum_font_size(n, archived_font)?;
            if n.attribute("adjustsFontSizeToFit").is_none() {
                values.push(("UIAdjustsFontSizeToFit", Value::Bool(true)));
            }
            if let Some((size, _)) = minimum {
                values.push(("UIMinimumFontSize", Value::Float(size)));
            }
            if let Some(mode) = line_break {
                values.push(("UILineBreakMode", Value::Int(mode)));
            }
            values.push(("UITextAlignment", Value::Int(text_alignment(n.attribute("textAlignment"))?)));
            if let Some((_, scale)) = minimum {
                values.push(("UIMinimumScaleFactor", Value::Float(scale)));
            }
            if n.attribute("adjustsLetterSpacingToFitWidth").is_some() {
                values.push(("UIAdjustsLetterSpacingToFit", Value::Bool(true)));
            }
            if n.attribute("enabled").is_some() {
                values.push(("UIEnabled", Value::Bool(false)));
            }
            // A preferred maximum width, a float, after the alignment, any
            // scale factor, any letter spacing and whether it is enabled
            // (three probes, two corpus storyboards).
            if let Some(w) = n.attribute("preferredMaxLayoutWidth") {
                values.push(("UIPreferredMaxLayoutWidth", Value::Float(number(w)? as f32)));
            }
            values.push(("UIDisableUpdateTextColorOnTraitCollectionChange", Value::Bool(declared_color)));
            // A custom class is swapped in, last (two probes).
            if n.attribute("customClass").is_some() {
                let class = runtime_class_name(n, scene.module, "UILabel")?;
                values.push(("UIClassName", nib.string(&class)));
                values.push(("UIOriginalClassName", nib.string("UILabel")));
                Object::new("UIClassSwapper", values)
            } else {
                Object::new("UILabel", values)
            }
        }
        "textField" => {
            only_attributes(n, &[
                ("opaque", Some("NO")), ("clipsSubviews", Some("YES")), ("contentMode", Some("scaleToFill")),
                ("contentHorizontalAlignment", Some("left")), ("contentVerticalAlignment", Some("center")), ("borderStyle", None),
                ("textAlignment", None), ("minimumFontSize", None), ("clearButtonMode", None), ("placeholder", None), ("text", None), ("enabled", Some("NO")),
                ("hidden", Some("YES")), ("restorationIdentifier", None), ("translatesAutoresizingMaskIntoConstraints", Some("NO")), ("id", None),
                ("customClass", None), ("customModule", None), ("customModuleProvider", None), ("horizontalHuggingPriority", None),
                ("verticalHuggingPriority", None), ("tag", None), ("alpha", None), ("horizontalCompressionResistancePriority", None),
                ("verticalCompressionResistancePriority", None), ("usesAttributedText", Some("YES")),
                ("adjustsFontForContentSizeCategory", Some("YES")), ("clearsOnBeginEditing", Some("YES")),
                // `fixedFrame` changes nothing beside a frame (one probe).
                ("fixedFrame", Some("YES")),
                ("userInteractionEnabled", Some("NO")), ("adjustsFontSizeToFit", Some("NO")), ("insetsLayoutMarginsFromSafeArea", Some("NO")),
                ("layoutMarginsFollowReadableWidth", Some("YES")), ("preservesSuperviewLayoutMargins", Some("YES")),
            ])?;
            // Empty attributed text: no font or text colour, the empty
            // attributed string and text after the alignment, and the text
            // colour updated on trait changes (one probe); other attributed
            // text isn't established.
            let attributed = n.attribute("usesAttributedText").is_some();
            if attributed {
                let empty = child(n, "attributedString", "attributedText").is_some_and(|a| a.children().all(|c| !c.is_element()));
                if !empty || n.attribute("text").is_some() || children(n, "fontDescription").next().is_some() || children(n, "color").any(|c| c.attribute("key") == Some("textColor")) {
                    return fail("a text field's attributed text other than an empty one is not supported by this ibtool");
                }
            }
            // `none` is the style a text field without one has (one probe).
            let border = match n.attribute("borderStyle") {
                None | Some("none") => None,
                Some("line") => Some(1),
                Some("bezel") => Some(2),
                Some("roundedRect") => Some(3),
                Some(other) => return fail(format!("borderStyle=\"{other}\" on <textField> is not supported by this ibtool")),
            };
            let alignment = text_alignment(n.attribute("textAlignment"))?;
            let clear_button_mode = match n.attribute("clearButtonMode") {
                None => None,
                Some("whileEditing") => Some(1),
                Some("unlessEditing") => Some(2),
                Some("always") => Some(3),
                Some(other) => return fail(format!("clearButtonMode=\"{other}\" on <textField> is not supported by this ibtool")),
            };
            only_children(n, &["rect", "autoresizingMask", "nil", "color", "fontDescription", "textInputTraits", "constraints", "connections", "accessibility", "attributedString"])?;
            if !attributed && children(n, "attributedString").next().is_some() {
                return fail("a text field's attributed text without usesAttributedText is not supported by this ibtool");
            }
            accessibility(nib, scene, n, &name)?;
            let traits = children(n, "textInputTraits").next().ok_or("text field without text input traits")?;
            let trait_values = text_input_traits(nib, traits, false)?;
            for c in children(n, "connections") {
                only_children(c, &["outlet", "action"])?;
                for o in children(c, "outlet") {
                    only_attributes(o, &[("property", Some("delegate")), ("destination", None), ("id", None)])?;
                    let destination = attr(o, "destination")?;
                    // A custom object of the scene (four probes).
                    if custom_object(n, destination) {
                        scene.control_outlets.push(("delegate".into(), name.clone(), view_name(destination)));
                        continue;
                    }
                    if destination != scene.vc_id {
                        return fail("a text field's delegate other than the scene's view controller or a custom object is not supported by this ibtool");
                    }
                    scene.control_outlets.push(("delegate".into(), name.clone(), "upstream".into()));
                }
                for a in children(c, "action") {
                    only_attributes(a, &[("selector", None), ("destination", None), ("eventType", None), ("id", None)])?;
                    let Some(target) = action_target(scene, a)? else { continue };
                    let mask = match attr(a, "eventType")? {
                        "valueChanged" => 4096,
                        "primaryActionTriggered" => 8192,
                        "editingDidBegin" => 65536,
                        "editingChanged" => 131072,
                        "editingDidEnd" => 262144,
                        "editingDidEndOnExit" => 524288,
                        other => return fail(format!("a text field's {other} action is not supported by this ibtool")),
                    };
                    scene.actions.push((attr(a, "selector")?.to_string(), name.clone(), mask, target.into()));
                }
            }
            // No text colour at all is the same as a nil one.
            let text_color = match (child(n, "color", "textColor"), child(n, "nil", "textColor")) {
                (Some(c), None) => Some(c),
                (None, _) => None,
                _ => return fail("a text field needs one text colour or nil"),
            };
            if let Some(c) = children(n, "color").find(|c| !matches!(c.attribute("key"), Some("textColor" | "backgroundColor"))) {
                return fail(format!("a text field's {} colour is not supported by this ibtool", c.attribute("key").unwrap_or("unkeyed")));
            }
            // Its background colour after its frame (one of the xib
            // corpus's).
            if let Some(c) = child(n, "color", "backgroundColor") {
                values.push(("UIBackgroundColor", color(nib, c)?));
            }
            values.push(("UIDeepDrawRect", Value::Bool(true)));
            hidden_and_tag(&mut values, n)?;
            // Interaction disabled after them, as a plain view's (two probes
            // and a corpus storyboard).
            if n.attribute("userInteractionEnabled").is_some() {
                values.push(("UIUserInteractionDisabled", Value::Bool(true)));
            }
            values.push(("UIAutoresizeSubviews", Value::Bool(true)));
            values.extend(mask_key(nib, scene, n)?);
            alpha(&mut values, n)?;
            if n.attribute("clipsSubviews").is_some() {
                values.push(("UIClipsToBounds", Value::Bool(true)));
            }
            if does_not_translate(scene, n) {
                values.push(("UIViewDoesNotTranslateAutoresizingMaskIntoConstraints", Value::Bool(true)));
            }
            if let Some(own) = own_constraints(nib, scene, n, &name)? {
                values.push(("UIViewAutolayoutConstraints", own));
            }
            // Its hugging when given, each 250 unless given (two probes);
            // beside a restoration identifier it isn't established.
            if n.attribute("horizontalHuggingPriority").is_some() || n.attribute("verticalHuggingPriority").is_some() {
                if n.attribute("restorationIdentifier").is_some() {
                    return fail("a text field's hugging beside a restoration identifier is not supported by this ibtool");
                }
                given_hugging(nib, &mut values, n);
            }
            // Then its compression resistance (one probe); beside a
            // restoration identifier it isn't established.
            if n.attribute("restorationIdentifier").is_some() && (n.attribute("horizontalCompressionResistancePriority").is_some() || n.attribute("verticalCompressionResistancePriority").is_some()) {
                return fail("a text field's compression resistance beside a restoration identifier is not supported by this ibtool");
            }
            compression_resistance(nib, &mut values, n);
            margins(&mut values, n)?;
            restoration_identifier(nib, &mut values, n);
            values.push(("UIViewSemanticContentAttribute", Value::Int(0)));
            nib.large_content(&mut values);
            if n.attribute("enabled").is_some() {
                values.push(("UIDisabled", Value::Bool(true)));
            }
            values.push(("UIContentHorizontalAlignment", Value::Int(1)));
            if n.attribute("adjustsFontForContentSizeCategory").is_some() {
                if attributed {
                    return fail("a text field's attributed text in a font that adjusts is not supported by this ibtool");
                }
                values.push(("UIAdjustsFontForContentSizeCategory", Value::Bool(true)));
            }
            if !attributed {
                values.push(("UIFont", font(nib, child(n, "fontDescription", "fontDescription"), None)?));
            }
            if let Some(placeholder) = n.attribute("placeholder") {
                values.push(("UIPlaceholder", nib.text(id, "placeholder", placeholder)));
            }
            values.push(("UITextAlignment", Value::Int(alignment)));
            if attributed {
                let empty = nib.string("");
                values.push(("UIAttributedText", Value::New(Object::new("NSAttributedString", vec![("NSString", empty)]))));
                values.push(("UIText", Value::New(Object::new("NSMutableString", vec![("NS.bytes", Value::Data(Vec::new()))]))));
            }
            if let Some(text) = n.attribute("text") {
                values.push(("UIText", nib.text(id, "text", text)));
            }
            if !attributed {
                let text_color = match text_color {
                    Some(c) => color(nib, c)?,
                    None => nib.system_color("labelColor", &SystemColor::Gray([0.0, 1.0]))?,
                };
                values.push(("UITextColor", text_color));
            }
            if let Some(border) = border {
                values.push(("UIBorderStyle", Value::Int(border)));
            }
            if n.attribute("clearsOnBeginEditing").is_some() {
                values.push(("UIClearsOnBeginEditing", Value::Bool(true)));
            }
            // Not when the document turns it off (a corpus storyboard).
            if n.attribute("adjustsFontSizeToFit").is_none() {
                values.push(("UIAdjustsFontSizeToFit", Value::Bool(true)));
            }
            values.push(("UIMinimumFontSize", Value::Float(number(attr(n, "minimumFontSize")?)? as f32)));
            if let Some(mode) = clear_button_mode {
                values.push(("UIClearButtonMode", Value::Int(mode)));
            }
            values.push(("UIClearButtonOffset", doubles(&[3.0, 1.0])));
            values.extend(trait_values);
            values.push(("UIDisableTextColorUpdateOnTraitCollectionChange", Value::Bool(!attributed)));
            // A rounded rect's corner radius, iOS's (not tvOS's: a corpus
            // storyboard).
            if border == Some(3) && nib.platform == Platform::Ios {
                values.push(("UIRoundedRectBackgroundCornerRadius", Value::Double(0.0)));
            }
            // A custom class swaps in for it, as a button's does (three
            // probes).
            if n.attribute("customClass").is_some() {
                let class = runtime_class_name(n, scene.module, "UITextField")?;
                values.push(("UIClassName", nib.string(&class)));
                values.push(("UIOriginalClassName", nib.string("UITextField")));
                Object::new("UIClassSwapper", values)
            } else {
                Object::new("UITextField", values)
            }
        }
        "tableView" => table::subview_table(nib, scene, n, &name, &f)?,
        "collectionView" => collection::subview_collection(nib, scene, n, &name, &f)?,
        "visualEffectView" => {
            only_attributes(n, &[
                ("opaque", Some("NO")), ("clipsSubviews", Some("YES")), ("contentMode", None), ("fixedFrame", Some("YES")),
                ("insetsLayoutMarginsFromSafeArea", Some("NO")), ("translatesAutoresizingMaskIntoConstraints", Some("NO")), ("userInteractionEnabled", Some("NO")),
                ("id", None),
            ])?;
            only_children(n, &["rect", "autoresizingMask", "view", "blurEffect", "vibrancyEffect", "constraints", "userDefinedRuntimeAttributes"])?;
            // A mask beside a fixed frame: the flexible right and bottom
            // margins it has anyway (one of the corpus's).
            if let Some(m) = child(n, "autoresizingMask", "autoresizingMask") {
                only_attributes(m, &[("key", None), ("flexibleMaxX", Some("YES")), ("flexibleMaxY", Some("YES"))])?;
                if m.attribute("flexibleMaxX").is_none() || m.attribute("flexibleMaxY").is_none() {
                    return fail("a visual effect view's autoresizing mask other than flexible right and bottom margins is not supported by this ibtool");
                }
            }
            let pairs = runtime_attributes(nib, n, &name)?;
            scene.pairs.extend(pairs.into_iter().map(|p| (name.clone(), p)));
            if n.attribute("opaque").is_none() {
                return fail("an opaque visual effect view is not supported by this ibtool");
            }
            // A vibrancy effect is its blur's, with its own keys (five
            // probes).
            let vibrancy = children(n, "vibrancyEffect").next();
            if let Some(v) = vibrancy {
                only_attributes(v, &[])?;
                only_children(v, &["blurEffect"])?;
                if children(n, "blurEffect").next().is_some() || children(v, "blurEffect").count() != 1 {
                    return fail("a visual effect view's vibrancy effect beside a blur effect, or without one, is not supported by this ibtool");
                }
            }
            let blur = children(vibrancy.unwrap_or(n), "blurEffect").next().ok_or("a visual effect view without a blur effect is not supported by this ibtool")?;
            only_attributes(blur, &[("style", None)])?;
            // UIBlurEffectStyle, and for the newer styles the automatic one.
            let (automatic, style) = match attr(blur, "style")? {
                "extraLight" => (None, 0),
                "light" => (None, 1),
                "dark" => (None, 2),
                "regular" => (Some(4), 1),
                "prominent" => (Some(5), 0),
                other => return fail(format!("blur style {other} is not supported by this ibtool")),
            };
            let content = child(n, "view", "contentView").ok_or("a visual effect view without a content view")?;
            only_attributes(content, &[
                ("key", None), ("insetsLayoutMarginsFromSafeArea", Some("NO")), ("opaque", Some("NO")), ("clipsSubviews", Some("YES")), ("multipleTouchEnabled", Some("YES")), ("contentMode", Some("center")),
                ("id", None),
            ])?;
            only_children(content, &["rect", "autoresizingMask", "subviews", "constraints"])?;
            for required in ["opaque", "clipsSubviews", "multipleTouchEnabled", "contentMode"] {
                if content.attribute(required).is_none() {
                    return fail(format!("a visual effect view's content view without {required} is not supported by this ibtool"));
                }
            }
            for m in children(content, "autoresizingMask") {
                if autoresizing_mask(m)? != 18 {
                    return fail("a visual effect view's content view with another autoresizing mask is not supported by this ibtool");
                }
            }
            // Its content view is its child, holding its subviews.
            let content_name = view_name(attr(content, "id")?);
            scene.subviews.push((Some(name.clone()), content_name.clone()));
            scene.effect_content_views.push(content_name.clone());
            let mut cv = Vec::new();
            geometry(&mut cv, &frame(content)?);
            let mut inner = Vec::new();
            for s in children(content, "subviews") {
                for c in s.children().filter(|c| c.is_element()) {
                    let outer = scene.parent.replace(content_name.clone());
                    let v = subview(nib, scene, c);
                    scene.parent = outer;
                    inner.push(v?);
                }
            }
            if !inner.is_empty() {
                cv.push(("UISubviews", nib.array("NSMutableArray", inner)));
            }
            cv.extend([("UIDeepDrawRect", Value::Bool(true)), ("UIMultipleTouchEnabled", Value::Bool(true)), ("UIAutoresizeSubviews", Value::Bool(true))]);
            cv.push(("UIAutoresizingMask", Value::Int(document_mask(nib, scene, content)?)));
            // Not on tvOS, nor its effect view's (19 probes).
            if nib.platform != Platform::Tvos {
                cv.push(("UIShouldNotAdaptToMaterials", Value::Bool(true)));
            }
            cv.push(("UIContentMode", Value::Int(4)));
            cv.push(("UIClipsToBounds", Value::Bool(true)));
            // A vibrancy effect's tints it white (five probes).
            if vibrancy.is_some() {
                cv.push(("UITintColor", nib.system_color("whiteColor", &SystemColor::Gray([1.0, 1.0]))?));
            }
            // Its constraints with its subviews, as a container's, listed
            // after its subviews (one probe).
            if let Some(own) = own_constraints(nib, scene, content, &content_name)? {
                cv.push(("UIViewAutolayoutConstraints", own));
                scene.effect_contents.push(content_name.clone());
            }
            if content.attribute("insetsLayoutMarginsFromSafeArea").is_some() {
                cv.push(("UIViewInsetsLayoutMarginsFromSafeArea", Value::Int(0)));
            }
            cv.push(("UIViewSemanticContentAttribute", Value::Int(0)));
            nib.large_content(&mut cv);
            values.push(("UIDeepDrawRect", Value::Bool(true)));
            // Turned off, after `UIDeepDrawRect` (one probe).
            if n.attribute("userInteractionEnabled").is_some() {
                values.push(("UIUserInteractionDisabled", Value::Bool(true)));
            }
            values.push(("UIAutoresizeSubviews", Value::Bool(true)));
            values.push(("UIAutoresizingMask", Value::Int(36)));
            if nib.platform != Platform::Tvos {
                values.push(("UIShouldNotAdaptToMaterials", Value::Bool(true)));
            }
            let mode = content_mode(n.attribute("contentMode").unwrap_or("scaleToFill"))?;
            if mode != 0 {
                values.push(("UIContentMode", Value::Int(mode)));
            }
            if n.attribute("clipsSubviews").is_some() {
                values.push(("UIClipsToBounds", Value::Bool(true)));
            }
            if does_not_translate(scene, n) {
                values.push(("UIViewDoesNotTranslateAutoresizingMaskIntoConstraints", Value::Bool(true)));
            }
            // Its own constraints, listed after its content view (one probe).
            if let Some(own) = own_constraints(nib, scene, n, &name)? {
                values.push(("UIViewAutolayoutConstraints", own));
                scene.effect_contents.push(name.clone());
            }
            if n.attribute("insetsLayoutMarginsFromSafeArea").is_some() {
                values.push(("UIViewInsetsLayoutMarginsFromSafeArea", Value::Int(0)));
            }
            values.push(("UIViewSemanticContentAttribute", Value::Int(0)));
            nib.large_content(&mut values);
            let mut effect = Vec::new();
            let (class, automatic_key, style_key) = match vibrancy {
                Some(_) => ("UIVibrancyEffect", "UIVibrancyEffectBlurAutomaticStyle", "UIVibrancyEffectBlurStyle"),
                None => ("UIBlurEffect", "UIBlurEffectAutomaticStyle", "UIBlurEffectStyle"),
            };
            if let Some(a) = automatic {
                effect.push((automatic_key, Value::Int(a)));
            }
            effect.push((style_key, Value::Int(style)));
            values.push(("UIVisualEffectViewEffect", Value::New(Object::new(class, effect))));
            values.push(("UIVisualEffectViewGroupName", Value::Nil));
            values.push(("UIVisualEffectViewContentView", Value::New(Object::new("_UIVisualEffectContentView", cv).named(content_name))));
            Object::new("UIVisualEffectView", values)
        }
        "pickerView" => {
            // Also a table's header or footer view (a corpus storyboard).
            only_attributes(n, &[
                ("contentMode", Some("scaleToFill")), ("hidden", Some("YES")), ("translatesAutoresizingMaskIntoConstraints", Some("NO")), ("id", None), ("key", None),
                ("preservesSuperviewLayoutMargins", Some("YES")), ("insetsLayoutMarginsFromSafeArea", Some("NO")),
                ("layoutMarginsFollowReadableWidth", Some("YES")),
            ])?;
            if !matches!(n.attribute("key"), None | Some("tableHeaderView" | "tableFooterView")) {
                return fail(format!("key=\"{}\" on <pickerView> is not supported by this ibtool", n.attribute("key").unwrap_or("")));
            }
            only_children(n, &["rect", "autoresizingMask", "color", "constraints", "connections"])?;
            view_connections(scene, n, &name)?;
            for c in children(n, "color") {
                if c.attribute("key") != Some("backgroundColor") {
                    return fail("picker view colours other than a background colour are not supported by this ibtool");
                }
                values.push(("UIBackgroundColor", color(nib, c)?));
            }
            values.push(("UIDeepDrawRect", Value::Bool(true)));
            values.push(("UIOpaque", Value::Bool(true)));
            hidden_and_tag(&mut values, n)?;
            values.push(("UIAutoresizeSubviews", Value::Bool(true)));
            values.extend(mask_key(nib, scene, n)?);
            if does_not_translate(scene, n) {
                values.push(("UIViewDoesNotTranslateAutoresizingMaskIntoConstraints", Value::Bool(true)));
            }
            if let Some(own) = own_constraints(nib, scene, n, &name)? {
                values.push(("UIViewAutolayoutConstraints", own));
            }
            values.push(("UIViewContentHuggingPriority", nib.string("{250, 250}")));
            // Preserving its superview's margins after its hugging, as a
            // view's (one probe).
            margins(&mut values, n)?;
            values.push(("UIViewSemanticContentAttribute", Value::Int(0)));
            nib.large_content(&mut values);
            values.push(("UIAllowSelectingCells", Value::Bool(true)));
            Object::new("UIPickerView", values)
        }
        "datePicker" => {
            // An inline style (UIPickerStyle 3), its mode unless date and time
            // (UIDatePickerMode), a countdown timer's duration, its date, its
            // earliest and latest dates, its minute interval, 0 unless given,
            // and that its date isn't the time it loads
            // (docs/clean-room/ibtool.md, "Attributes of views").
            only_attributes(n, &[
                ("contentMode", Some("scaleToFill")), ("contentHorizontalAlignment", Some("center")), ("contentVerticalAlignment", Some("center")),
                ("datePickerMode", None), ("minuteInterval", None), ("style", None), ("translatesAutoresizingMaskIntoConstraints", Some("NO")), ("id", None),
                // `fixedFrame` changes nothing, nor does a countdown's duration
                // in the document (17 probes).
                ("fixedFrame", Some("YES")), ("useCurrentDate", Some("NO")), ("countDownDuration", None),
            ])?;
            only_children(n, &["rect", "autoresizingMask", "date", "constraints", "connections"])?;
            if let Some(m) = child(n, "autoresizingMask", "autoresizingMask") {
                if m.attributes().any(|a| a.name() != "key" && !(matches!(a.name(), "flexibleMaxX" | "flexibleMaxY") && a.value() == "YES")) || m.attributes().len() != 3 {
                    return fail("a date picker's autoresizing mask other than flexible right and bottom margins is not supported by this ibtool");
                }
            }
            for c in children(n, "connections") {
                only_children(c, &["action"])?;
                for a in children(c, "action") {
                    only_attributes(a, &[("selector", None), ("destination", None), ("eventType", None), ("id", None)])?;
                    let Some(target) = action_target(scene, a)? else { continue };
                    scene.actions.push((attr(a, "selector")?.to_string(), name.clone(), control_event(attr(a, "eventType")?)?, target.into()));
                }
            }
            // A xib archives the document's date as `UIDate`, after the
            // mode, and so does a storyboard naming its deployment target (a
            // `<deployment>` with a version, iOS 8 on) or deploying before
            // iOS 14 (a corpus storyboard at iOS 12 to 15), where Xcode
            // archives the time it compiles instead: there this ibtool
            // archives the document's date, Xcode's own output differing
            // from run to run (fifteen probes). A xib deploying before iOS
            // 17 is a storyboard's (`as_storyboard`, eight probes). A
            // countdown timer has none (two probes).
            let versioned = n.document().descendants().any(|d| d.has_tag_name("deployment") && d.attribute("version").is_some());
            let as_storyboard = nib.as_storyboard("a date picker")?;
            let dated = match nib.before(14) {
                _ if !as_storyboard || versioned => true,
                Some(before_14) => before_14,
                None => return fail("a storyboard's date picker needs --minimum-deployment-target for this ibtool"),
            };
            // Not using the current date, it archives the document's date
            // whatever the target (nine probes); without one, a storyboard's
            // is the time Xcode compiles it.
            let own_date = n.attribute("useCurrentDate").is_some();
            if own_date && as_storyboard && child(n, "date", "date").is_none() && n.attribute("datePickerMode") != Some("countDownTimer") {
                return fail("a date picker that doesn't use the current date and has none is not supported by this ibtool");
            }
            let date = match child(n, "date", "date").filter(|_| dated || own_date) {
                Some(d) => {
                    only_attributes(d, &[("key", Some("date")), ("timeIntervalSinceReferenceDate", None)])?;
                    Some(number(attr(d, "timeIntervalSinceReferenceDate")?)?)
                }
                None => None,
            };
            let mode = match n.attribute("datePickerMode").unwrap_or("dateAndTime") {
                "time" => Some(0),
                "date" => Some(1),
                "dateAndTime" => None,
                "countDownTimer" => Some(3),
                other => return fail(format!("date picker mode {other} is not supported by this ibtool")),
            };
            let style = match n.attribute("style") {
                None => None,
                // Xcode lays wheels out at its own width: refused.
                Some("inline") => Some(3),
                Some(other) => return fail(format!("date picker style {other} is not supported by this ibtool")),
            };
            if mode == Some(3) && style.is_some() {
                return fail("a countdown timer with a style is not supported by this ibtool");
            }
            values.extend([("UIDeepDrawRect", Value::Bool(true)), ("UIOpaque", Value::Bool(true)), ("UIAutoresizeSubviews", Value::Bool(true))]);
            values.push(("UIAutoresizingMask", Value::Int(36)));
            if does_not_translate(scene, n) {
                values.push(("UIViewDoesNotTranslateAutoresizingMaskIntoConstraints", Value::Bool(true)));
            }
            if let Some(own) = own_constraints(nib, scene, n, &name)? {
                values.push(("UIViewAutolayoutConstraints", own));
            }
            values.push(("UIViewSemanticContentAttribute", Value::Int(0)));
            nib.large_content(&mut values);
            if children(n, "date").any(|d| !matches!(d.attribute("key"), Some("date" | "minimumDate" | "maximumDate"))) {
                return fail("a date picker's dates other than its own, its earliest and its latest are not supported by this ibtool");
            }
            if let Some(s) = style {
                values.push(("UIPickerStyle", Value::Int(s)));
            }
            if let Some(m) = mode {
                values.push(("UIDatePickerMode", Value::Int(m)));
            }
            // 0 unless given, and left out at 1, UIDatePicker's default (three
            // probes); a date's, without minutes, 0 as a storyboard has it
            // (`as_storyboard`, twelve probes by mode and target).
            let interval: i64 = n.attribute("minuteInterval").map_or(Ok(0), |i| i.parse().map_err(|_| format!("not a number: {i}")))?;
            let interval = if mode == Some(1) && as_storyboard { 0 } else { interval };
            if mode == Some(3) {
                // A countdown timer has no dates, and one interval as its
                // duration, whatever the document's (18 probes).
                if interval != 0 {
                    values.push(("UICountDownDuration", Value::Float(60.0 * interval as f32)));
                }
            } else {
                values.extend(picker_dates(n, date)?);
            }
            if interval != 1 {
                values.push(("UIMinuteInterval", Value::Int(interval)));
            }
            if mode == Some(3) || own_date {
                values.push(("UIDatePickerUseCurrentDateDuringDecoding", Value::Bool(false)));
            }
            Object::new("UIDatePicker", values)
        }
        "segmentedControl" => {
            // Its segments are its subviews, the selected one last, each
            // 0x32 at (0, 16) whatever the control's size, positioned by
            // index (the first none, the second 3, the rest 1); `UISegments`
            // lists them in order (24 probes).
            only_attributes(n, &[
                ("opaque", Some("NO")), ("contentMode", Some("scaleToFill")), ("contentHorizontalAlignment", Some("left")),
                ("contentVerticalAlignment", Some("top")), ("segmentControlStyle", None), ("selectedSegmentIndex", None),
                ("translatesAutoresizingMaskIntoConstraints", Some("NO")), ("fixedFrame", Some("YES")), ("id", None),
                ("hidden", Some("YES")), ("tag", None), ("alpha", None), ("horizontalHuggingPriority", None), ("verticalHuggingPriority", None),
            ])?;
            // `fixedFrame` changes nothing beside a frame (one probe), nor
            // does the deprecated bar style (one probe).
            if !matches!(n.attribute("segmentControlStyle"), None | Some("plain" | "bar")) {
                return fail("a segmented control style other than plain or bar is not supported by this ibtool");
            }
            only_children(n, &["rect", "autoresizingMask", "segments", "constraints", "connections", "color"])?;
            if children(n, "color").any(|c| c.attribute("key") != Some("backgroundColor")) {
                return fail("a segmented control's colours other than its background are not supported by this ibtool");
            }
            for c in children(n, "connections") {
                only_children(c, &["action"])?;
                for a in children(c, "action") {
                    only_attributes(a, &[("selector", None), ("destination", None), ("eventType", Some("valueChanged")), ("id", None)])?;
                    let Some(target) = action_target(scene, a)? else { continue };
                    scene.actions.push((attr(a, "selector")?.to_string(), name.clone(), 4096, target.into()));
                }
            }
            let id = attr(n, "id")?;
            let segments: Vec<Node> = children(n, "segments").flat_map(|ss| children(ss, "segment")).collect();
            let selected: usize = attr(n, "selectedSegmentIndex")?.parse().map_err(|_| "a segmented control's selected index must be a number")?;
            if segments.len() < 2 || selected >= segments.len() {
                return fail("a segmented control with fewer than two segments, or none selected, is not supported by this ibtool");
            }
            let mut built = Vec::new();
            for (i, sg) in segments.iter().enumerate() {
                only_attributes(*sg, &[("title", None), ("width", None)])?;
                let mut sv = vec![("UIBounds", doubles(&[0.0, 0.0, 0.0, 32.0])), ("UICenter", doubles(&[0.0, 16.0]))];
                sv.extend([("UIDeepDrawRect", Value::Bool(true)), ("UIAutoresizeSubviews", Value::Bool(true)), ("UIViewSemanticContentAttribute", Value::Int(0))]);
                nib.large_content(&mut sv);
                sv.push(("UISegmentInfo", nib.text(id, &format!("segmentTitles[{i}]"), attr(*sg, "title")?)));
                // Its fixed width, single precision, which leaves its bounds
                // alone (one probe).
                if let Some(w) = sg.attribute("width") {
                    sv.push(("UISegmentWidth", Value::Float(number(w)? as f32)));
                }
                sv.push(("UISegmentStyle", Value::Int(5)));
                match i {
                    0 => {}
                    1 => sv.push(("UISegmentPosition", Value::Int(3))),
                    _ => sv.push(("UISegmentPosition", Value::Int(1))),
                }
                built.push((i, format!("{name} segment {i}"), Object::new("UISegment", sv)));
            }
            let order: Vec<String> = built.iter().map(|b| b.1.clone()).collect();
            let selected_segment = built.remove(selected);
            built.push(selected_segment);
            let subviews = built.into_iter().map(|(_, segment_name, o)| Value::New(o.named(segment_name))).collect();
            values.push(("UISubviews", nib.array("NSMutableArray", subviews)));
            // Its background after its segments (one probe).
            if let Some(c) = child(n, "color", "backgroundColor") {
                values.push(("UIBackgroundColor", color(nib, c)?));
            }
            values.push(("UIDeepDrawRect", Value::Bool(true)));
            hidden_and_tag(&mut values, n)?;
            values.push(("UIAutoresizeSubviews", Value::Bool(true)));
            values.extend(mask_key(nib, scene, n)?);
            alpha(&mut values, n)?;
            if does_not_translate(scene, n) {
                values.push(("UIViewDoesNotTranslateAutoresizingMaskIntoConstraints", Value::Bool(true)));
            }
            if let Some(own) = own_constraints(nib, scene, n, &name)? {
                values.push(("UIViewAutolayoutConstraints", own));
            }
            // Its hugging, 250 each unless given (one probe).
            values.push(("UIViewContentHuggingPriority", hugging(nib, n)));
            values.push(("UIViewSemanticContentAttribute", Value::Int(0)));
            nib.large_content(&mut values);
            values.extend([
                ("UIContentVerticalAlignment", Value::Int(1)),
                ("UIContentVerticalAlignment2", Value::Int(1)),
                ("UIContentHorizontalAlignment", Value::Int(1)),
            ]);
            // Pointer interaction is iOS's: a tvOS segmented control has none
            // (a corpus storyboard).
            if nib.platform == Platform::Ios {
                values.push(("UIPointerInteractionEnabled", Value::Bool(true)));
            }
            values.push(("UISegments", nib.array("NSMutableArray", order.into_iter().map(reference).collect())));
            values.push(("UISelectedSegmentIndex", Value::Int(selected as i64)));
            Object::new("UISegmentedControl", values)
        }
        "navigationBar" => {
            // A navigation bar in a view: a view's keys, hugging
            // `{250, 250}`, zero directional margins, then its items
            // (navigation items as a controller's, each referring back to
            // it, defined here and listed with their bar button items in its
            // turn among the objects), `UIBarPosition` 2 and, not
            // translucent, `UIBarTranslucence` 2 (two probes). Its items'
            // actions on the controller or first responder are event
            // connections without a mask.
            only_attributes(n, &[
                ("contentMode", Some("scaleToFill")), ("translucent", Some("NO")), ("translatesAutoresizingMaskIntoConstraints", Some("NO")), ("id", None),
                ("horizontalCompressionResistancePriority", None), ("verticalCompressionResistancePriority", None),
            ])?;
            only_children(n, &["rect", "items", "constraints"])?;
            if !scene.lists_toolbar_items {
                return fail("a navigation bar in a table, a cell or a collection view is not supported by this ibtool");
            }
            if n.attribute("translatesAutoresizingMaskIntoConstraints").is_none() {
                return fail("a navigation bar translating its mask is not supported by this ibtool");
            }
            // Translucent, the default, it is not opaque and its
            // translucence is 1 (one probe).
            let translucent = n.attribute("translucent").is_none();
            let mut items = Vec::new();
            let mut names = Vec::new();
            // None at all are left out (nine probes, iOS and tvOS); an empty
            // list isn't established.
            let listed = children(n, "items").next().is_some();
            if listed && !children(n, "items").any(|l| children(l, "navigationItem").next().is_some()) {
                return fail("a navigation bar's empty list of items is not supported by this ibtool");
            }
            for list in children(n, "items") {
                only_children(list, &["navigationItem"])?;
                for i in children(list, "navigationItem") {
                    let item_name = format!("bar item {}", attr(i, "id")?);
                    if i.descendants().any(|d| matches!(d.attribute("key"), Some("customView" | "backBarButtonItem"))) {
                        return fail("a navigation bar's back bar button items and custom views are not supported by this ibtool");
                    }
                    let parts = navigation_item_with(nib, i, &item_name, scene.vc_id, first_responder(n))?;
                    if !parts.title_parts.is_empty() {
                        return fail("a title view with subviews or constraints in a navigation bar is not supported by this ibtool");
                    }
                    if !parts.pairs.is_empty() {
                        return fail("runtime attributes of a navigation bar's bar button items are not supported by this ibtool");
                    }
                    if !parts.segues.is_empty() {
                        return fail("a navigation bar's bar button items' segues are not supported by this ibtool");
                    }
                    let Value::New(mut o) = parts.value else { unreachable!() };
                    o.values.push(("UINavigationBar", reference(name.clone())));
                    items.push(Value::New(o));
                    // Its bar button items in its own turn, after the
                    // views' beside the bar (a corpus storyboard).
                    scene.toolbar_items.push((item_name.clone(), parts.bar_items));
                    names.push(item_name);
                    for (selector, source, _) in parts.actions {
                        scene.actions.push((selector, source, 0, "upstream".into()));
                    }
                    for (selector, source) in parts.responder_actions {
                        scene.actions.push((selector, source, 0, "responder".into()));
                    }
                }
            }
            values.push(("UIDeepDrawRect", Value::Bool(true)));
            if !translucent {
                values.push(("UIOpaque", Value::Bool(true)));
            }
            values.push(("UIAutoresizeSubviews", Value::Bool(true)));
            values.push(("UIAutoresizingMask", Value::Int(36)));
            if does_not_translate(scene, n) {
                values.push(("UIViewDoesNotTranslateAutoresizingMaskIntoConstraints", Value::Bool(true)));
            }
            if let Some(own) = own_constraints(nib, scene, n, &name)? {
                values.push(("UIViewAutolayoutConstraints", own));
            }
            values.push(("UIViewContentHuggingPriority", nib.string("{250, 250}")));
            compression_resistance(nib, &mut values, n);
            // None on tvOS, where only a bar without items has been shown
            // (four probes).
            if nib.platform == Platform::Tvos {
                if listed || !translucent || n.attributes().any(|a| a.name().ends_with("Priority")) {
                    return fail("a tvOS navigation bar in a view with items, priorities or no translucence is not supported by this ibtool");
                }
            } else {
                values.push(("UIViewLayoutMargins", doubles(&[0.0; 4])));
                values.push(("UIViewLayoutMarginsAreDirectional", Value::Bool(true)));
            }
            values.push(("UIViewSemanticContentAttribute", Value::Int(0)));
            nib.large_content(&mut values);
            if listed {
                values.push(("UIItems", nib.array("NSMutableArray", items)));
            }
            values.push(("UIBarPosition", Value::Int(2)));
            values.push(("UIBarTranslucence", Value::Int(if translucent { 1 } else { 2 })));
            scene.toolbar_items.push((name.clone(), names));
            Object::new("UINavigationBar", values)
        }
        "toolbar" => {
            // A toolbar: a view's keys, hugging `{250, 250}`, then its items
            // (as a navigation item's, defined here and listed in its turn
            // among the objects), `UIBarPosition` 1 and `UIBarTranslucence`
            // 1 (two probes). Items with segues are refused.
            only_attributes(n, &[
                ("opaque", Some("NO")), ("clearsContextBeforeDrawing", Some("NO")), ("contentMode", Some("scaleToFill")),
                ("translatesAutoresizingMaskIntoConstraints", Some("NO")), ("id", None),
                ("customClass", None), ("customModule", None), ("customModuleProvider", None),
                // `fixedFrame` changes nothing (one probe).
                ("fixedFrame", Some("YES")), ("barStyle", Some("black")),
            ])?;
            only_children(n, &["rect", "autoresizingMask", "items", "constraints"])?;
            if !scene.lists_toolbar_items {
                return fail("a toolbar in a table, a cell or a collection view is not supported by this ibtool");
            }
            if n.attribute("opaque").is_none() || n.attribute("translatesAutoresizingMaskIntoConstraints").is_none() {
                return fail("an opaque toolbar, or one translating its mask, is not supported by this ibtool");
            }
            let mut items = Vec::new();
            let mut names = Vec::new();
            for list in children(n, "items") {
                only_children(list, &["barButtonItem"])?;
                for b in children(list, "barButtonItem") {
                    let (mut actions, mut segues) = (Vec::new(), Vec::new());
                    let item_name = format!("toolbar item {}", attr(b, "id")?);
                    let mut responder_actions = Vec::new();
                    let object = bar_button_item(nib, b, &item_name, scene.vc_id, &mut actions, &mut segues, first_responder(n), &mut responder_actions, None)?;
                    if !segues.is_empty() {
                        return fail("a toolbar item's segues are not supported by this ibtool");
                    }
                    // Its actions on the controller or the first responder
                    // are event connections without a mask, sorting before
                    // the controls' (two probes); its custom view's keep
                    // their masks (one probe).
                    for (selector, source, mask) in actions {
                        scene.actions.push((selector, source, mask, "upstream".into()));
                    }
                    for (selector, source) in responder_actions {
                        scene.actions.push((selector, source, 0, "responder".into()));
                    }
                    items.push(Value::New(object.named(item_name.clone())));
                    if let Some(v) = custom_view(b) {
                        scene.item_views.push((item_name.clone(), view_name(attr(v, "id")?)));
                    }
                    names.push(item_name);
                }
            }
            values.push(("UIDeepDrawRect", Value::Bool(true)));
            values.push(("UIAutoresizeSubviews", Value::Bool(true)));
            // Its mask as any view's; an empty one is UIToolbar's own,
            // flexible width and top margin (three probes).
            let mask = match document_mask(nib, scene, n)? {
                0 => 10,
                m => m,
            };
            values.push(("UIAutoresizingMask", Value::Int(mask)));
            if n.attribute("clearsContextBeforeDrawing").is_some() {
                values.push(("UIClearsContextBeforeDrawing", Value::Bool(false)));
            }
            if does_not_translate(scene, n) {
                values.push(("UIViewDoesNotTranslateAutoresizingMaskIntoConstraints", Value::Bool(true)));
            }
            if let Some(own) = own_constraints(nib, scene, n, &name)? {
                values.push(("UIViewAutolayoutConstraints", own));
            }
            values.push(("UIViewContentHuggingPriority", nib.string("{250, 250}")));
            values.push(("UIViewSemanticContentAttribute", Value::Int(0)));
            nib.large_content(&mut values);
            // Empty, its items are the nib's one empty array, where a tab bar's
            // are an array of their own (a probe and three corpus storyboards).
            let items = if items.is_empty() { nib.empty_array() } else { nib.array("NSArray", items) };
            // A black style before its items, as a navigation
            // controller's toolbar's (a corpus storyboard).
            if n.attribute("barStyle").is_some() {
                values.push(("UIBarStyle", Value::Int(1)));
            }
            values.push(("UIItems", items));
            values.push(("UIBarPosition", Value::Int(1)));
            values.push(("UIBarTranslucence", Value::Int(1)));
            scene.toolbar_items.push((name.clone(), names));
            // A custom class swaps in for it, last (one probe).
            if n.attribute("customClass").is_some() {
                let class = runtime_class_name(n, scene.module, "UIToolbar")?;
                values.push(("UIClassName", nib.string(&class)));
                values.push(("UIOriginalClassName", nib.string("UIToolbar")));
                Object::new("UIClassSwapper", values)
            } else {
                Object::new("UIToolbar", values)
            }
        }
        "wkWebView" => {
            // A WKWebView with the default configuration (no media types
            // needing a user action, default preferences): a view's keys,
            // then WebKit's, its defaults for this SDK (two probes).
            only_attributes(n, &[
                ("opaque", Some("NO")), ("contentMode", Some("scaleToFill")), ("translatesAutoresizingMaskIntoConstraints", Some("NO")), ("id", None),
                // `fixedFrame` changes nothing (one probe).
                ("fixedFrame", Some("YES")), ("clipsSubviews", Some("YES")), ("userInteractionEnabled", Some("NO")),
                ("customClass", None), ("customModule", None), ("customModuleProvider", None), ("restorationIdentifier", None),
            ])?;
            only_children(n, &["rect", "autoresizingMask", "color", "constraints", "wkWebViewConfiguration", "connections", "userDefinedRuntimeAttributes"])?;
            // Its runtime attributes, key-value pairs as a label's (one
            // probe).
            let pairs = runtime_attributes(nib, n, &name)?;
            scene.pairs.extend(pairs.into_iter().map(|p| (name.clone(), p)));
            // Its outlets (a navigation delegate) as any view's (one probe).
            view_connections(scene, n, &name)?;
            if children(n, "color").any(|c| c.attribute("key") != Some("backgroundColor")) {
                return fail("web view colours other than the background are not supported by this ibtool");
            }
            let configuration = child(n, "wkWebViewConfiguration", "configuration").ok_or("a web view without a configuration is not supported by this ibtool")?;
            only_attributes(configuration, &[("key", Some("configuration"))])?;
            only_children(configuration, &["audiovisualMediaTypes", "wkPreferences"])?;
            let media = child(configuration, "audiovisualMediaTypes", "mediaTypesRequiringUserActionForPlayback");
            let preferences = child(configuration, "wkPreferences", "preferences");
            if !media.is_some_and(|m| m.attributes().count() == 2 && m.attribute("none") == Some("YES"))
                || !preferences.is_some_and(|p| p.attributes().count() == 1 && !p.has_children())
            {
                return fail("a web view configuration other than the default is not supported by this ibtool");
            }
            if let Some(c) = child(n, "color", "backgroundColor") {
                values.push(("UIBackgroundColor", color(nib, c)?));
            }
            values.push(("UIDeepDrawRect", Value::Bool(true)));
            if n.attribute("opaque").is_none() {
                values.push(("UIOpaque", Value::Bool(true)));
            }
            // Not interactive, then clipping after the mask, as a plain
            // view's (one probe).
            if n.attribute("userInteractionEnabled").is_some() {
                values.push(("UIUserInteractionDisabled", Value::Bool(true)));
            }
            values.push(("UIAutoresizeSubviews", Value::Bool(true)));
            values.extend(mask_key(nib, scene, n)?);
            if n.attribute("clipsSubviews").is_some() {
                values.push(("UIClipsToBounds", Value::Bool(true)));
            }
            if does_not_translate(scene, n) {
                values.push(("UIViewDoesNotTranslateAutoresizingMaskIntoConstraints", Value::Bool(true)));
            }
            if let Some(own) = own_constraints(nib, scene, n, &name)? {
                values.push(("UIViewAutolayoutConstraints", own));
            }
            restoration_identifier(nib, &mut values, n);
            values.push(("UIViewSemanticContentAttribute", Value::Int(0)));
            nib.large_content(&mut values);
            let empty = nib.string("");
            let configuration = Object::new("WKWebViewConfiguration", vec![
                ("processPool", Value::New(Object::new("WKProcessPool", vec![]))),
                ("preferences", Value::New(Object::new("WKPreferences", vec![
                    ("minimumFontSize", Value::Double(0.0)),
                    ("javaScriptCanOpenWindowsAutomatically", Value::Bool(false)),
                    ("javaScriptEnabled", Value::Bool(true)),
                    ("textInteractionEnabled", Value::Bool(true)),
                    ("shouldPrintBackgrounds", Value::Bool(false)),
                ]))),
                ("userContentController", Value::New(Object::new("WKUserContentController", vec![]))),
                ("websiteDataStore", Value::New(Object::new("WKWebsiteDataStore", vec![("isDefaultDataStore", Value::Bool(true))]))),
                ("suppressesIncrementalRendering", Value::Bool(false)),
                ("applicationNameForUserAgent", empty),
                ("allowsAirPlayForMediaPlayback", Value::Bool(true)),
                ("drawsBackground", Value::Bool(true)),
                ("dataDetectorTypes", Value::Int(127)),
                ("allowsInlineMediaPlayback", Value::Bool(false)),
                ("allowsInlineMediaPlaybackAfterFullscreen", Value::Bool(false)),
                ("mediaTypesRequiringUserActionForPlayback", Value::Bool(false)),
                ("selectionGranularity", Value::Int(0)),
                ("allowsPictureInPictureMediaPlayback", Value::Bool(true)),
                ("ignoresViewportScaleLimits", Value::Bool(false)),
                ("dragLiftDelay", Value::Int(0)),
                ("textInteractionGesturesEnabled", Value::Bool(true)),
                ("longPressActionsEnabled", Value::Bool(true)),
                ("systemPreviewEnabled", Value::Bool(false)),
                ("shouldDecidePolicyBeforeLoadingQuickLookPreview", Value::Bool(true)),
                ("scrollToTextFragmentMarkingEnabled", Value::Bool(true)),
                ("multiRepresentationHEICInsertionEnabled", Value::Bool(false)),
                ("scrollToTextFragmentIndicatorEnabled", Value::Bool(true)),
            ]);
            values.push(("configuration", Value::New(configuration)));
            values.push(("allowsBackForwardNavigationGestures", Value::Bool(false)));
            values.push(("customUserAgent", nib.string("")));
            values.push(("allowsLinkPreview", Value::Bool(true)));
            values.push(("findInteractionEnabled", Value::Bool(false)));
            // A custom class swaps in for it, last (one probe).
            if n.attribute("customClass").is_some() {
                let class = runtime_class_name(n, scene.module, "WKWebView")?;
                values.push(("UIClassName", nib.string(&class)));
                values.push(("UIOriginalClassName", nib.string("WKWebView")));
                Object::new("UIClassSwapper", values)
            } else {
                Object::new("WKWebView", values)
            }
        }
        "arscnView" => {
            // An ARSCNView: a view's keys, its background white unless the
            // document gives one, then SceneKit's with their defaults, its
            // `backgroundColor` the document's background or nil (two
            // probes, two corpus storyboards).
            only_attributes(n, &[
                ("clipsSubviews", Some("YES")), ("multipleTouchEnabled", Some("YES")), ("contentMode", Some("scaleToFill")),
                ("translatesAutoresizingMaskIntoConstraints", Some("NO")), ("id", None),
            ])?;
            only_children(n, &["rect", "autoresizingMask", "color", "constraints", "connections"])?;
            for required in ["clipsSubviews", "multipleTouchEnabled"] {
                if n.attribute(required).is_none() {
                    return fail(format!("a SceneKit view without {required} is not supported by this ibtool"));
                }
            }
            if children(n, "color").any(|c| c.attribute("key") != Some("backgroundColor")) {
                return fail("a SceneKit view's colours other than its background are not supported by this ibtool");
            }
            view_connections(scene, n, &name)?;
            let background = match child(n, "color", "backgroundColor") {
                Some(c) => {
                    let Value::New(o) = color(nib, c)? else { return fail("a shared SceneKit view background is not supported by this ibtool") };
                    let colour_name = o.name.clone().unwrap_or_else(|| nib.fresh());
                    values.push(("UIBackgroundColor", Value::New(o.named(colour_name.clone()))));
                    reference(colour_name)
                }
                None => {
                    values.push(("UIBackgroundColor", nib.system_color("whiteColor", &SystemColor::Gray([1.0, 1.0]))?));
                    Value::Nil
                }
            };
            values.extend([
                ("UIDeepDrawRect", Value::Bool(true)),
                ("UIOpaque", Value::Bool(true)),
                ("UIMultipleTouchEnabled", Value::Bool(true)),
                ("UIAutoresizeSubviews", Value::Bool(true)),
            ]);
            values.extend(mask_key(nib, scene, n)?);
            values.push(("UIClipsToBounds", Value::Bool(true)));
            if does_not_translate(scene, n) {
                values.push(("UIViewDoesNotTranslateAutoresizingMaskIntoConstraints", Value::Bool(true)));
            }
            if let Some(own) = own_constraints(nib, scene, n, &name)? {
                values.push(("UIViewAutolayoutConstraints", own));
            }
            values.push(("UIViewSemanticContentAttribute", Value::Int(0)));
            nib.large_content(&mut values);
            values.extend([
                ("loops", Value::Bool(true)),
                ("playing", Value::Bool(false)),
                ("autoenablesDefaultLighting", Value::Bool(false)),
                ("jitteringEnabled", Value::Bool(false)),
                ("temporalAntialiasingEnabled", Value::Bool(false)),
                ("allowsCameraControl", Value::Bool(false)),
                ("backgroundColor", background),
                ("ibSceneName", Value::Nil),
                ("ibWantsMultisampling", Value::Bool(false)),
                ("ibPreferredRenderingAPI", Value::Int(0)),
            ]);
            Object::new("ARSCNView", values)
        }
        "webView" => {
            // A UIWebView: a view's keys, then a nil delegate, whether it
            // scales pages to fit, and phone number detection (seven probes,
            // `fixedFrame` changing nothing).
            only_attributes(n, &[
                ("contentMode", Some("scaleToFill")), ("scalesPageToFit", Some("YES")), ("fixedFrame", Some("YES")),
                ("translatesAutoresizingMaskIntoConstraints", Some("NO")), ("id", None),
            ])?;
            only_children(n, &["rect", "autoresizingMask", "color", "constraints", "dataDetectorType", "connections"])?;
            // Its outlets (a delegate) as any view's (one probe).
            view_connections(scene, n, &name)?;
            // Data detectors given are UIDataDetectorTypes (phone numbers 1,
            // links 2), left out when none; without them, phone numbers
            // (three probes).
            let detectors = data_detectors(n)?.unwrap_or(1);
            for c in children(n, "color") {
                if c.attribute("key") != Some("backgroundColor") {
                    return fail("web view colours other than a background colour are not supported by this ibtool");
                }
                values.push(("UIBackgroundColor", color(nib, c)?));
            }
            values.extend([("UIDeepDrawRect", Value::Bool(true)), ("UIOpaque", Value::Bool(true)), ("UIAutoresizeSubviews", Value::Bool(true))]);
            // The document's mask, 36 without one, even when constrained
            // (three probes); constrained in a xib deploying before iOS 17,
            // 36 (two corpus xibs at iOS 12 and 16, as `document_mask`).
            let early_xib = nib.xib && does_not_translate(scene, n) && nib.as_storyboard("a view not translating its autoresizing mask")?;
            let mask = match children(n, "autoresizingMask").next() {
                _ if early_xib => 36,
                Some(m) => autoresizing_mask(m)?,
                None => 36,
            };
            if mask != 0 {
                values.push(("UIAutoresizingMask", Value::Int(mask)));
            }
            if does_not_translate(scene, n) {
                values.push(("UIViewDoesNotTranslateAutoresizingMaskIntoConstraints", Value::Bool(true)));
            }
            if let Some(own) = own_constraints(nib, scene, n, &name)? {
                values.push(("UIViewAutolayoutConstraints", own));
            }
            values.push(("UIViewSemanticContentAttribute", Value::Int(0)));
            nib.large_content(&mut values);
            values.push(("UIDelegate", Value::Nil));
            if n.attribute("scalesPageToFit").is_some() {
                values.push(("UIScalesPageToFit", Value::Bool(true)));
            }
            if detectors != 0 {
                values.push(("UIDataDetectorTypes", Value::Int(detectors)));
            }
            Object::new("UIWebView", values)
        }
        "mapView" => {
            // An MKMapView: a view's keys, zero layout margins, then MapKit's
            // with their defaults but for the scale and compass (five
            // probes).
            only_attributes(n, &[
                ("clipsSubviews", Some("YES")), ("multipleTouchEnabled", Some("YES")), ("contentMode", Some("scaleToFill")), ("mapType", Some("standard")),
                ("showsScale", Some("YES")), ("showsCompass", Some("NO")), ("translatesAutoresizingMaskIntoConstraints", Some("NO")), ("id", None),
            ])?;
            only_children(n, &["rect", "constraints", "connections"])?;
            for required in ["clipsSubviews", "multipleTouchEnabled"] {
                if n.attribute(required).is_none() {
                    return fail(format!("a map view without {required} is not supported by this ibtool"));
                }
            }
            view_connections(scene, n, &name)?;
            values.extend([
                ("UIDeepDrawRect", Value::Bool(true)),
                ("UIOpaque", Value::Bool(true)),
                ("UIMultipleTouchEnabled", Value::Bool(true)),
                ("UIAutoresizeSubviews", Value::Bool(true)),
                ("UIAutoresizingMask", Value::Int(36)),
                ("UIClipsToBounds", Value::Bool(true)),
            ]);
            if does_not_translate(scene, n) {
                values.push(("UIViewDoesNotTranslateAutoresizingMaskIntoConstraints", Value::Bool(true)));
            }
            if let Some(own) = own_constraints(nib, scene, n, &name)? {
                values.push(("UIViewAutolayoutConstraints", own));
            }
            values.push(("UIViewLayoutMargins", doubles(&[0.0; 4])));
            values.push(("UIViewSemanticContentAttribute", Value::Int(0)));
            nib.large_content(&mut values);
            values.extend([
                ("MKDelegate", Value::Nil),
                ("MKMapType", Value::Int(0)),
                ("MKZoomEnabled", Value::Bool(true)),
                ("MKScrollEnabled", Value::Bool(true)),
                ("MKShowsUserLocation", Value::Bool(false)),
                // Neither on tvOS (ten probes).
                ("MKPitchEnabled", Value::Bool(nib.platform != Platform::Tvos)),
                ("MKRotateEnabled", Value::Bool(nib.platform != Platform::Tvos)),
                ("MKShowsBuildings", Value::Bool(true)),
                ("MKShowsTraffic", Value::Bool(false)),
                ("MKShowsCompass", Value::Bool(n.attribute("showsCompass").is_none())),
                ("MKShowsScaleKey", Value::Bool(n.attribute("showsScale").is_some())),
                ("MKShowsPointsOfInterest", Value::Bool(true)),
                ("MKPointOfInterestFilter", Value::Nil),
            ]);
            let configuration = Object::new("MKStandardMapConfiguration", vec![
                ("MKMapConfigurationElevationStyle", Value::Int(0)),
                ("MKMapConfigurationShowsTraffic", Value::Bool(false)),
                ("MKMapConfigurationShowsHiking", Value::Bool(false)),
                ("MKMapConfigurationShowsTopographicFeatures", Value::Bool(false)),
                ("MKMapConfigurationPointOfInterestFilter", Value::Nil),
                ("MKStandardMapConfigurationEmphasisStyle", Value::Int(0)),
            ]);
            values.push(("MKPreferredConfiguration", Value::New(configuration)));
            values.push(("MKPitchButtonVisibility", Value::Int(1)));
            values.push(("MKShowsUserTrackingButton", Value::Bool(false)));
            Object::new("MKMapView", values)
        }
        "searchBar" => {
            only_attributes(n, &[
                ("key", Some("tableHeaderView")), ("contentMode", Some("redraw")), ("text", None), ("placeholder", None), ("barStyle", Some("black")),
                ("searchBarStyle", Some("minimal")), ("translucent", Some("NO")), ("translatesAutoresizingMaskIntoConstraints", Some("NO")), ("id", None),
            ])?;
            only_children(n, &["rect", "autoresizingMask", "textInputTraits", "constraints", "connections"])?;
            view_connections(scene, n, &name)?;
            let traits = child(n, "textInputTraits", "textInputTraits").ok_or("a search bar without text input traits")?;
            only_attributes(traits, &[("key", None)])?;
            values.push(("UIDeepDrawRect", Value::Bool(true)));
            if n.attribute("translucent").is_some() {
                values.push(("UIOpaque", Value::Bool(true)));
            }
            values.push(("UIAutoresizeSubviews", Value::Bool(true)));
            values.extend(mask_key(nib, scene, n)?);
            values.push(("UIContentMode", Value::Int(3)));
            if does_not_translate(scene, n) {
                values.push(("UIViewDoesNotTranslateAutoresizingMaskIntoConstraints", Value::Bool(true)));
            }
            if let Some(own) = own_constraints(nib, scene, n, &name)? {
                values.push(("UIViewAutolayoutConstraints", own));
            }
            values.push(("UIViewContentHuggingPriority", nib.string("{250, 250}")));
            values.push(("UIViewSemanticContentAttribute", Value::Int(0)));
            nib.large_content(&mut values);
            if n.attribute("barStyle").is_some() {
                values.push(("UIBarStyle", Value::Int(1)));
            }
            values.push(("UISearchBarTranslucence", Value::Int(if n.attribute("translucent").is_some() { 2 } else { 1 })));
            values.push(("UIText", nib.text(id, "text", n.attribute("text").unwrap_or(""))));
            if let Some(p) = n.attribute("placeholder") {
                values.push(("UIPlaceholder", nib.text(id, "placeholder", p)));
            }
            values.push(("UIEnablesReturnKeyAutomatically", Value::Bool(false)));
            values.push(("UISecureTextEntry", Value::Bool(false)));
            if n.attribute("searchBarStyle").is_some() {
                values.push(("UISearchBarStyle", Value::Int(2)));
            }
            Object::new("UISearchBar", values)
        }
        "textView" if nib.platform != Platform::Ios => {
            // Its text's default colour and its highlight are its own (a
            // corpus xib).
            return fail("an Apple TV's text view is not supported by this ibtool");
        }
        "textView" => {
            only_attributes(n, &[
                ("clipsSubviews", Some("YES")), ("multipleTouchEnabled", Some("YES")), ("contentMode", Some("scaleToFill")), ("textAlignment", None),
                ("text", None), ("editable", Some("NO")), ("selectable", Some("NO")), ("scrollEnabled", Some("NO")), ("bounces", Some("NO")),
                ("bouncesZoom", Some("NO")), ("showsHorizontalScrollIndicator", Some("NO")), ("showsVerticalScrollIndicator", Some("NO")),
                ("indicatorStyle", None), ("alwaysBounceVertical", Some("YES")),
                ("delaysContentTouches", Some("NO")), ("canCancelContentTouches", Some("NO")),
                ("clearsContextBeforeDrawing", Some("NO")), ("contentInsetAdjustmentBehavior", None),
                ("adjustsFontForContentSizeCategory", Some("YES")), ("translatesAutoresizingMaskIntoConstraints", Some("NO")), ("id", None),
                ("customClass", None), ("customModule", None), ("customModuleProvider", None), ("hidden", Some("YES")), ("tag", None), ("alpha", None),
                ("userInteractionEnabled", Some("NO")),
                // `fixedFrame` changes nothing, nor does Interface Builder's
                // placeholder intrinsic size (one probe each).
                ("fixedFrame", Some("YES")), ("placeholderIntrinsicWidth", None), ("placeholderIntrinsicHeight", None), ("keyboardDismissMode", None),
                ("horizontalHuggingPriority", None), ("verticalHuggingPriority", None), ("horizontalCompressionResistancePriority", None),
                ("verticalCompressionResistancePriority", None), ("usesAttributedText", Some("YES")), ("insetsLayoutMarginsFromSafeArea", Some("NO")),
                ("layoutMarginsFollowReadableWidth", Some("YES")), ("preservesSuperviewLayoutMargins", Some("YES")),
            ])?;
            only_children(n, &[
                "rect", "autoresizingMask", "color", "nil", "string", "fontDescription", "textInputTraits", "constraints", "connections", "accessibility",
                "userDefinedRuntimeAttributes", "dataDetectorType", "attributedString", "edgeInsets", "directionalEdgeInsets",
            ])?;
            let attributed = n.attribute("usesAttributedText").is_some();
            if attributed != child(n, "attributedString", "attributedText").is_some() {
                return fail("a text view's attributed text without usesAttributedText, or the other way round, is not supported by this ibtool");
            }
            // Data detectors given are UIDataDetectorTypes after its
            // alignment (phone numbers 1, links 2; two probes).
            let detectors = data_detectors(n)?.unwrap_or(0);
            // An accessibility configuration as any view's (one probe), and
            // runtime attributes as a label's (one probe).
            accessibility(nib, scene, n, &name)?;
            let pairs = runtime_attributes(nib, n, &name)?;
            scene.pairs.extend(pairs.into_iter().map(|p| (name.clone(), p)));
            for c in children(n, "color") {
                if !matches!(c.attribute("key"), Some("backgroundColor" | "textColor")) {
                    return fail("text view colours other than its background and text are not supported by this ibtool");
                }
            }
            // No text colour is the same as nil.
            let text_color = match (child(n, "color", "textColor"), child(n, "nil", "textColor")) {
                (Some(c), None) => Some(c),
                (None, _) => None,
                _ => return fail("a text view with a text colour and nil is not supported by this ibtool"),
            };
            let text = match (n.attribute("text"), children(n, "string").find(|c| c.attribute("key") == Some("text"))) {
                (Some(t), None) => Some(t.to_string()),
                (None, Some(s)) => {
                    only_attributes(s, &[("key", Some("text"))])?;
                    Some(s.text().unwrap_or("").to_string())
                }
                (None, None) => None,
                _ => return fail("a text view with two texts is not supported by this ibtool"),
            };
            let traits = children(n, "textInputTraits").next().ok_or("text view without text input traits")?;
            if traits.attribute("secureTextEntry").is_some() {
                return fail("a secure text view is not supported by this ibtool");
            }
            let trait_values = text_input_traits(nib, traits, true)?;
            for c in children(n, "connections") {
                only_children(c, &["outlet"])?;
                for o in children(c, "outlet") {
                    only_attributes(o, &[("property", Some("delegate")), ("destination", None), ("id", None)])?;
                    if attr(o, "destination")? != scene.vc_id {
                        return fail("a text view's delegate other than the scene's view controller is not supported by this ibtool");
                    }
                    scene.control_outlets.push(("delegate".into(), name.clone(), "upstream".into()));
                }
            }
            let scrolls = n.attribute("scrollEnabled").is_none();
            // An opaque grey white background is the system background.
            if let Some(c) = child(n, "color", "backgroundColor") {
                let background = if nib.color_matched && opaque_grey_white(c)? { system_color_named(nib, "systemBackgroundColor")? } else { color(nib, c)? };
                values.push(("UIBackgroundColor", background));
            }
            values.push(("UIDeepDrawRect", Value::Bool(true)));
            values.push(("UIOpaque", Value::Bool(true)));
            hidden_and_tag(&mut values, n)?;
            if n.attribute("userInteractionEnabled").is_some() {
                values.push(("UIUserInteractionDisabled", Value::Bool(true)));
            }
            if n.attribute("multipleTouchEnabled").is_some() {
                values.push(("UIMultipleTouchEnabled", Value::Bool(true)));
            }
            values.push(("UIAutoresizeSubviews", Value::Bool(true)));
            values.extend(mask_key(nib, scene, n)?);
            // Not clearing its context after its mask, before its clipping
            // (a corpus storyboard); beside an alpha it isn't established.
            if n.attribute("clearsContextBeforeDrawing").is_some() {
                if n.attribute("alpha").is_some() {
                    return fail("a text view not clearing its context beside an alpha is not supported by this ibtool");
                }
                values.push(("UIClearsContextBeforeDrawing", Value::Bool(false)));
            }
            alpha(&mut values, n)?;
            // A text view that doesn't scroll doesn't clip either.
            if n.attribute("clipsSubviews").is_some() && scrolls {
                values.push(("UIClipsToBounds", Value::Bool(true)));
            }
            if does_not_translate(scene, n) {
                values.push(("UIViewDoesNotTranslateAutoresizingMaskIntoConstraints", Value::Bool(true)));
            }
            if let Some(own) = own_constraints(nib, scene, n, &name)? {
                values.push(("UIViewAutolayoutConstraints", own));
            }
            // Its hugging and compression resistance when given, after its
            // constraints (four probes).
            given_hugging(nib, &mut values, n);
            compression_resistance(nib, &mut values, n);
            margins(&mut values, n)?;
            values.push(("UIViewSemanticContentAttribute", Value::Int(0)));
            nib.large_content(&mut values);
            values.push(("UIScrollViewIndicatorInsetAdjustmentBehavior", Value::Int(1)));
            // Its indicator style (UIScrollViewIndicatorStyle: black 1, white
            // 2; two probes).
            indicator_style(&mut values, n)?;
            if n.attribute("bounces").is_some() {
                values.push(("UIBounceEnabled", Value::Bool(false)));
            }
            if n.attribute("showsHorizontalScrollIndicator").is_some() {
                values.push(("UIShowsHorizontalScrollIndicator", Value::Bool(false)));
            }
            if n.attribute("showsVerticalScrollIndicator").is_some() {
                values.push(("UIShowsVerticalScrollIndicator", Value::Bool(false)));
            }
            scrolling_touches(&mut values, n);
            if n.attribute("bouncesZoom").is_none() {
                values.push(("UIBouncesZoom", Value::Bool(true)));
            }
            // Bouncing vertically after it, as a scroll view's (a corpus
            // storyboard).
            if n.attribute("alwaysBounceVertical").is_some() {
                values.push(("UIAlwaysBounceVertical", Value::Bool(true)));
            }
            // Its keyboard dismiss mode after `UIBouncesZoom`, as a table's
            // (onDrag 1, interactive 2: one probe).
            keyboard_dismissal(&mut values, n)?;
            values.push(("UIScrollViewContentInsetAdjustmentBehavior", inset_adjustment(n)?));
            let (alignment, font_node, attributed_font) = if attributed {
                if text.is_some() || child(n, "fontDescription", "fontDescription").is_some() || n.attribute("textAlignment").is_some() || text_color.is_some() {
                    return fail("a text view's attributed text beside its own text, font, alignment or colour is not supported by this ibtool");
                }
                let (font, alignment) = attributed_text_view(nib, n, &mut values)?;
                (alignment, None, Some(font))
            } else {
                (text_alignment(n.attribute("textAlignment"))?, Some(child(n, "fontDescription", "fontDescription").ok_or("a text view without a font")?), None)
            };
            // The text is attributed with its colour, font and alignment
            // (AppKit's NSTextAlignment: right 1, center 2; left left out),
            // which the view's own values then refer to.
            if let Some(text) = text {
                // In `Base.lproj` its text is localizable as `<id>.text`, the
                // attributed text's string its development value (one probe).
                // Text longer than 512 characters is its own mutable string,
                // the attributed text's another; a localizable short one that
                // fits a tagged pointer (Objective-C's: 7 ASCII characters,
                // 9 of a 6-bit alphabet, 11 of a 5-bit one) is one object
                // with the localizable string, which the attributed text
                // then refers to (19 probes).
                let id = attr(n, "id")?;
                let (utf16, utf8) = (text.encode_utf16().count(), text.len());
                if (utf16 > 512) != (utf8 > 512) {
                    return fail("a text view's non-ASCII text of about 512 characters is not supported by this ibtool");
                }
                let long = utf16 > 512;
                let mutable = |t: &str| Value::New(Object::new("NSMutableString", vec![("NS.bytes", Value::Data(t.as_bytes().to_vec()))]));
                let tagged = nib.localizable && !text.is_empty() && tagged_pointer_string(&text);
                let string = if long && !nib.localizable {
                    values.push(("UIText", mutable(&text)));
                    mutable(&text)
                } else {
                    let localized = nib.text(id, "text", &text);
                    if tagged {
                        let Value::New(o) = localized else { return fail("a text view's text as a shared string") };
                        values.push(("UIText", Value::New(o.named(format!("text {id}")))));
                        reference(format!("text {id}"))
                    } else {
                        values.push(("UIText", localized));
                        if long { mutable(&text) } else { nib.string(&text) }
                    }
                };
                // Text views of equal attributes share one dictionary (a
                // fuzzed storyboard, two probes).
                let describe = |n: Option<Node>| n.map(|n| n.attributes().map(|a| format!("{}={}", a.name(), a.value())).collect::<Vec<_>>().join(" "));
                let key = format!("text view attributes:{:?}:{:?}:{alignment}", describe(text_color), describe(font_node));
                let attributes = match nib.existing(&key) {
                    Some(shared) => shared,
                    None => {
                        let mut attributes = Vec::new();
                        if let Some(c) = text_color {
                            attributes.extend([nib.string("NSColor"), color(nib, c)?]);
                        }
                        attributes.extend([nib.string("NSFont"), font(nib, font_node, None)?]);
                        let mut paragraph = Vec::new();
                        let ns_alignment = match alignment {
                            0 => None,
                            1 => Some(2),
                            2 => Some(1),
                            other => Some(other),
                        };
                        if let Some(a) = ns_alignment {
                            paragraph.push(("NSAlignment", Value::Int(a)));
                        }
                        paragraph.push(("NSTabStops", Value::Nil));
                        attributes.extend([nib.string("NSParagraphStyle"), Value::New(Object::new("NSMutableParagraphStyle", paragraph))]);
                        let Value::New(dictionary) = nib.array("NSDictionary", attributes) else { unreachable!("a new array") };
                        nib.shared(key, || dictionary)
                    }
                };
                values.push(("UIAttributedText", Value::New(Object::new("NSAttributedString", vec![("NSString", string), ("NSAttributes", attributes)]))));
            }
            if n.attribute("adjustsFontForContentSizeCategory").is_some() {
                values.push(("UIAdjustsFontForContentSizeCategory", Value::Bool(true)));
            }
            let view_font = match attributed_font {
                Some(f) => f,
                None => font(nib, font_node, None)?,
            };
            values.push(("UIFont", view_font));
            if let Some(c) = text_color {
                values.push(("UITextColor", color(nib, c)?));
            }
            values.push(("UITextAlignment", Value::Int(alignment)));
            // Not editable before its data detectors (a corpus storyboard).
            if n.attribute("editable").is_some() {
                values.push(("UIEditable", Value::Bool(false)));
            }
            if detectors != 0 {
                values.push(("UIDataDetectorTypes", Value::Int(detectors)));
            }
            if n.attribute("selectable").is_some() {
                values.push(("UISelectable", Value::Bool(false)));
            }
            values.extend(trait_values);
            // Highlighted text is system blue, outlined in the secondary
            // system fill.
            let color_key = nib.string("NSColor");
            let blue = system_color_named(nib, "systemBlueColor")?;
            let outline_key = nib.string("NSTextHighlightOutlineColor");
            let fill = system_color_named(nib, "secondarySystemFillColor")?;
            values.push(("UITextHighlightAttributes", nib.array("NSDictionary", vec![color_key, blue, outline_key, fill])));
            values.push(("UITextAllowsNumberPadPopover", Value::Bool(true)));
            // A custom class swaps in for it, as a text field's does (one
            // probe).
            if n.attribute("customClass").is_some() {
                let class = runtime_class_name(n, scene.module, "UITextView")?;
                values.push(("UIClassName", nib.string(&class)));
                values.push(("UIOriginalClassName", nib.string("UITextView")));
                Object::new("UIClassSwapper", values)
            } else {
                Object::new("UITextView", values)
            }
        }
        "button" => {
            // `fixedFrame` is Interface Builder's alone, and a system button
            // is archived as a rounded-rect one; a custom one has no type.
            only_attributes(n, &[
                ("opaque", Some("NO")), ("contentMode", None), ("fixedFrame", Some("YES")), ("contentHorizontalAlignment", None),
                ("contentVerticalAlignment", None), ("buttonType", None), ("lineBreakMode", None), ("enabled", Some("NO")), ("selected", Some("YES")),
                ("clipsSubviews", Some("YES")), ("hidden", Some("YES")), ("tag", None), ("alpha", None), ("customClass", None), ("customModule", None),
                ("customModuleProvider", None), ("horizontalHuggingPriority", None), ("verticalHuggingPriority", None),
                ("horizontalCompressionResistancePriority", None), ("verticalCompressionResistancePriority", None),
                ("translatesAutoresizingMaskIntoConstraints", Some("NO")), ("insetsLayoutMarginsFromSafeArea", Some("NO")), ("layoutMarginsFollowReadableWidth", Some("YES")), ("preservesSuperviewLayoutMargins", Some("YES")), ("id", None),
                ("showsTouchWhenHighlighted", Some("YES")), ("userInteractionEnabled", Some("NO")),
                ("adjustsImageSizeForAccessibilityContentSizeCategory", Some("YES")), ("adjustsImageWhenHighlighted", Some("NO")),
                ("adjustsImageWhenDisabled", Some("NO")), ("pointerInteraction", Some("YES")),
            ])?;
            // UIControlContentHorizontalAlignment and its vertical one,
            // the centre left out.
            let horizontal = match n.attribute("contentHorizontalAlignment") {
                None | Some("center") => None,
                Some("left") => Some(1),
                Some("right") => Some(2),
                Some("fill") => Some(3),
                Some("leading") => Some(4),
                Some("trailing") => Some(5),
                Some(other) => return fail(format!("contentHorizontalAlignment=\"{other}\" on <button> is not supported by this ibtool")),
            };
            let vertical = match n.attribute("contentVerticalAlignment") {
                None | Some("center") => None,
                Some("top") => Some(1),
                Some("bottom") => Some(2),
                Some("fill") => Some(3),
                Some(other) => return fail(format!("contentVerticalAlignment=\"{other}\" on <button> is not supported by this ibtool")),
            };
            // `custom` is the type a button without one has (one probe).
            // The system image types have no font (four probes); their
            // states, which Xcode drops at least in part, are refused.
            if matches!(n.attribute("buttonType"), Some("detailDisclosure" | "infoLight" | "infoDark" | "contactAdd")) && children(n, "state").next().is_some() {
                return fail("states of a system image button are not supported by this ibtool");
            }
            let button_type = match n.attribute("buttonType") {
                Some("roundedRect" | "system") => Some(1),
                Some("detailDisclosure") => Some(2),
                Some("infoLight") => Some(3),
                Some("infoDark") => Some(4),
                Some("contactAdd") => Some(5),
                None | Some("custom") => None,
                Some(other) => return fail(format!("buttonType=\"{other}\" on <button> is not supported by this ibtool")),
            };
            only_children(n, &[
                "rect", "autoresizingMask", "state", "connections", "fontDescription", "color", "constraints", "userDefinedRuntimeAttributes", "accessibility",
                "inset", "buttonConfiguration", "edgeInsets", "directionalEdgeInsets",
            ])?;
            // A configuration replaces the states and font, which Xcode then
            // leaves out (four probes).
            let configuration = child(n, "buttonConfiguration", "configuration");
            if configuration.is_some() && (child(n, "fontDescription", "fontDescription").is_some() || child(n, "inset", "contentEdgeInsets").is_some()) {
                return fail("a button configuration beside a font or insets is not supported by this ibtool");
            }
            let pairs = runtime_attributes(nib, n, &name)?;
            scene.pairs.extend(pairs.into_iter().map(|p| (name.clone(), p)));
            accessibility(nib, scene, n, &name)?;
            // Its states by UIControlState, in that order whatever the
            // document's: normal 0, highlighted 1, disabled 2, selected 4,
            // focused 8.
            let mut states: Vec<(i64, &str, Node)> = Vec::new();
            for st in children(n, "state") {
                let key = attr(st, "key")?;
                let value = match key {
                    "normal" => 0,
                    "highlighted" => 1,
                    "disabled" => 2,
                    "selected" => 4,
                    "focused" => 8,
                    other => return fail(format!("a button's {other} state is not supported by this ibtool")),
                };
                if states.iter().any(|s| s.0 == value) {
                    return fail("a button with two of one state is not supported by this ibtool");
                }
                only_attributes(st, &[("key", None), ("title", None), ("image", None), ("backgroundImage", None), ("catalog", Some("system"))])?;
                if st.attribute("catalog").is_some() && (st.attribute("image").is_none() || st.attribute("backgroundImage").is_some()) {
                    return fail("a button state's system catalog beside a background image, or without an image, is not supported by this ibtool");
                }
                only_children(st, &["color", "preferredSymbolConfiguration", "imageReference"])?;
                if children(st, "imageReference").any(|r| r.attribute("key") != Some("image") || st.attribute("image").is_some()) || children(st, "imageReference").count() > 1 {
                    return fail("a button state's image references other than its image's are not supported by this ibtool");
                }
                for c in children(st, "color") {
                    if !matches!(c.attribute("key"), Some("titleColor" | "titleShadowColor")) {
                        return fail("button state colours other than title and title shadow colours are not supported by this ibtool");
                    }
                }
                states.push((value, key, st));
            }
            states.sort_by_key(|s| s.0);
            for c in children(n, "color") {
                if !matches!(c.attribute("key"), Some("backgroundColor" | "tintColor")) {
                    return fail("button colours other than background and tint colours are not supported by this ibtool");
                }
            }
            for c in children(n, "connections") {
                only_children(c, &["action", "segue"])?;
                for a in children(c, "action") {
                    only_attributes(a, &[("selector", None), ("destination", None), ("eventType", None), ("id", None)])?;
                    let Some(target) = action_target(scene, a)? else { continue };
                    let mask = control_event(attr(a, "eventType")?)?;
                    scene.actions.push((attr(a, "selector")?.to_string(), name.clone(), mask, target.into()));
                }
                // Xcode keeps only a control's last segue.
                if children(c, "segue").count() > 1 {
                    return fail("a control with more than one segue is not supported by this ibtool");
                }
                for sg in children(c, "segue") {
                    let placeholder = format!("upstream segue {}", scene.segues.len());
                    scene.segues.push(attr(sg, "id")?.to_string());
                    // A popover's anchor view, an outlet from its placeholder.
                    if let Some(anchor) = sg.attribute("popoverAnchorView") {
                        scene.view_outlets.push(("anchorView".into(), placeholder.clone(), view_name(anchor)));
                    }
                    // On touch up inside, a tvOS control's on its primary
                    // action (a corpus storyboard).
                    let mask = if nib.platform == Platform::Tvos { 8192 } else { 64 };
                    scene.actions.push(("perform:".into(), name.clone(), mask, placeholder));
                }
            }
            if let Some(c) = child(n, "color", "backgroundColor") {
                values.push(("UIBackgroundColor", color(nib, c)?));
            }
            values.push(("UIDeepDrawRect", Value::Bool(true)));
            if n.attribute("opaque").is_none() {
                values.push(("UIOpaque", Value::Bool(true)));
            }
            hidden_and_tag(&mut values, n)?;
            // Not taking touches, as a label's (two probes).
            if n.attribute("userInteractionEnabled").is_some() {
                values.push(("UIUserInteractionDisabled", Value::Bool(true)));
            }
            values.push(("UIAutoresizeSubviews", Value::Bool(true)));
            values.extend(mask_key(nib, scene, n)?);
            alpha(&mut values, n)?;
            // A content mode other than scale to fill after the mask (one
            // probe).
            let mode = content_mode(n.attribute("contentMode").unwrap_or("scaleToFill"))?;
            if mode != 0 {
                values.push(("UIContentMode", Value::Int(mode)));
            }
            if n.attribute("clipsSubviews").is_some() {
                if child(n, "color", "tintColor").is_some() {
                    return fail("a clipping button with a tint colour is not supported by this ibtool");
                }
                values.push(("UIClipsToBounds", Value::Bool(true)));
            }
            if let Some(c) = child(n, "color", "tintColor") {
                values.push(("UITintColor", color(nib, c)?));
            }
            if does_not_translate(scene, n) {
                values.push(("UIViewDoesNotTranslateAutoresizingMaskIntoConstraints", Value::Bool(true)));
            }
            if let Some(own) = own_constraints(nib, scene, n, &name)? {
                values.push(("UIViewAutolayoutConstraints", own));
            }
            // Hugging (each 250 unless given) and compression resistance
            // (each 750 unless given), when given (three probes).
            let given = |h: &str, v: &str| n.attribute(h).is_some() || n.attribute(v).is_some();
            // A system image button's, unless 750 both ways (three probes).
            let image_type = matches!(button_type, Some(2..=5));
            let both_750 = n.attribute("horizontalHuggingPriority") == Some("750") && n.attribute("verticalHuggingPriority") == Some("750");
            if !image_type {
                given_hugging(nib, &mut values, n);
            } else if !both_750 {
                values.push(("UIViewContentHuggingPriority", hugging(nib, n)));
            }
            if given("horizontalCompressionResistancePriority", "verticalCompressionResistancePriority") {
                let p = |k: &str| n.attribute(k).unwrap_or("750");
                let value = format!("{{{}, {}}}", p("horizontalCompressionResistancePriority"), p("verticalCompressionResistancePriority"));
                values.push(("UIViewContentCompressionResistancePriority", nib.string(&value)));
            }
            margins(&mut values, n)?;
            values.push(("UIViewSemanticContentAttribute", Value::Int(0)));
            nib.large_content(&mut values);
            // Selected, then disabled (two probes).
            if n.attribute("selected").is_some() {
                values.push(("UISelected", Value::Bool(true)));
            }
            if n.attribute("enabled").is_some() {
                values.push(("UIDisabled", Value::Bool(true)));
            }
            if let Some(v) = vertical {
                values.push(("UIContentVerticalAlignment", Value::Int(v)));
                values.push(("UIContentVerticalAlignment2", Value::Int(v)));
            }
            if let Some(h) = horizontal {
                values.push(("UIContentHorizontalAlignment", Value::Int(h)));
            }
            // Not on tvOS (three probes).
            if n.attribute("pointerInteraction").is_some() && nib.platform != Platform::Tvos {
                values.push(("UIPointerInteractionEnabled", Value::Bool(true)));
            }
            // Below iOS 15 a configured button also archives its normal
            // state, as an unconfigured one does, titled with the
            // configuration's title whatever the state's (a probe at iOS 13
            // to 15, four corpus documents at iOS 12), and image insets
            // (below). Other states, or no title, aren't established.
            let legacy_title = match nib.before(15) {
                _ if configuration.is_none() => None,
                Some(false) => None,
                Some(true) => {
                    let only_normal_title = matches!(states.as_slice(), [(0, _, st)] if st.attributes().all(|a| matches!(a.name(), "key" | "title")) && !st.has_children());
                    let title = configuration.and_then(|c| c.attribute("title"));
                    if !only_normal_title || title.is_none() || child(n, "inset", "imageEdgeInsets").is_some() || child(n, "inset", "titleEdgeInsets").is_some() {
                        return fail("a configured button below iOS 15 other than with a title and a normal state's title is not supported by this ibtool");
                    }
                    title
                }
                None => return fail("a configured button needs --minimum-deployment-target for this ibtool"),
            };
            let legacy = legacy_title.is_some();
            // And the configuration's image, a plain system symbol, shared
            // with the configuration (two probes, at iOS 13 and 14). One
            // with a symbol configuration of its own or by reference is
            // written otherwise and refused.
            let legacy_image = match configuration.filter(|_| legacy) {
                Some(c) if children(c, "imageReference").next().is_some() || children(c, "preferredSymbolConfiguration").next().is_some() => {
                    return fail("a configured button below iOS 15 with an image reference or a symbol configuration is not supported by this ibtool");
                }
                Some(c) => c.attribute("image"),
                None => None,
            };
            let mut stateful = Vec::new();
            for (value, key, st) in states.iter().filter(|_| configuration.is_none() || legacy) {
                stateful.push(nib.int_number(*value));
                let mut content = Vec::new();
                if let Some(title) = legacy_title.or(st.attribute("title")) {
                    // A localizable build's key is the state's, as normal's
                    // (`<id>.highlightedTitle`: one probe of each state).
                    content.push(("UITitle", nib.text(id, &format!("{key}Title"), title)));
                }
                if let Some(image) = st.attribute("image") {
                    content.push(("UIImage", nib.image_in(image, st.attribute("catalog"))?));
                }
                if let Some(symbol) = legacy_image {
                    content.push(("UIImage", nib.system_image(symbol)));
                }
                let reference = child(*st, "imageReference", "image");
                if let Some(r) = reference {
                    content.push(("UIImage", nib.image_reference(r)?));
                }
                if let Some(c) = child(*st, "preferredSymbolConfiguration", "preferredSymbolConfiguration") {
                    if st.attribute("image").is_none() && reference.is_none() {
                        return fail("a symbol configuration without an image is not supported by this ibtool");
                    }
                    content.push(("UIImageSymbolConfiguration", symbol_configuration(nib, c)?));
                }
                if let Some(image) = st.attribute("backgroundImage") {
                    content.push(("UIBackgroundImage", nib.image(image)));
                }
                // A rounded rectangle button's normal title colour in a
                // document saved for iOS 6 and earlier is left out when it
                // is that button's old default (two corpus storyboards).
                let old_default = |c: Node| {
                    n.attribute("buttonType") == Some("roundedRect")
                        && st.attribute("key") == Some("normal")
                        && n.document().root_element().attribute("variant") == Some("6xAndEarlier")
                        && c.attribute("red") == Some("0.19607843137254902")
                        && c.attribute("green") == Some("0.30980392156862746")
                        && c.attribute("blue") == Some("0.52156862745098043")
                        && c.attribute("alpha") == Some("1")
                };
                // A configured button's is its configuration's base
                // foreground colour (a corpus storyboard at iOS 12, a probe at
                // 14).
                let base = configuration.and_then(|c| child(c, "color", "baseForegroundColor")).filter(|_| legacy);
                if let Some(c) = base.or_else(|| child(*st, "color", "titleColor").filter(|c| !old_default(*c))) {
                    content.push(("UITitleColor", color(nib, c)?));
                }
                if let Some(c) = child(*st, "color", "titleShadowColor") {
                    content.push(("UIShadowColor", color(nib, c)?));
                }
                stateful.push(Value::New(Object::new("UIButtonContent", content)));
            }
            // No states at all, no stateful content (two probes).
            if (configuration.is_none() || legacy) && !stateful.is_empty() {
                values.push(("UIButtonStatefulContent", nib.array("NSMutableDictionary", stateful)));
            }
            // NSLineBreakMode unless the default middle truncation (two
            // probes).
            let line_break = match n.attribute("lineBreakMode") {
                None | Some("middleTruncation") => None,
                Some("wordWrap") => Some(0),
                Some("tailTruncation") => Some(4),
                Some(other) => return fail(format!("a button's lineBreakMode {other} is not supported by this ibtool")),
            };
            if let Some(mode) = line_break {
                if configuration.is_some() {
                    return fail("a button configuration beside a line break mode is not supported by this ibtool");
                }
                values.push(("UILineBreakMode", Value::Int(mode)));
            }
            // Showing touches when highlighted, after its states (two
            // probes); beside a line break mode it isn't established.
            if n.attribute("showsTouchWhenHighlighted").is_some() {
                if line_break.is_some() {
                    return fail("a button showing touches beside a line break mode is not supported by this ibtool");
                }
                values.push(("UIShowsTouchWhenHighlighted", Value::Bool(true)));
            }
            // Turning off adjusting the image when highlighted leaves the
            // key out; adjusting its size for accessibility follows the
            // disabled one (one probe).
            if n.attribute("adjustsImageWhenHighlighted").is_none() {
                values.push(("UIAdjustsImageWhenHighlighted", Value::Bool(true)));
            }
            if n.attribute("adjustsImageWhenDisabled").is_none() {
                values.push(("UIAdjustsImageWhenDisabled", Value::Bool(true)));
            }
            if n.attribute("adjustsImageSizeForAccessibilityContentSizeCategory").is_some() {
                values.push(("UIAdjustsImageSizeForAccessibilityContentSizeCategory", Value::Bool(true)));
            }
            if let Some(t) = button_type {
                values.push(("UIButtonType", Value::Int(t)));
            }
            // A custom button's default font is larger.
            let default_size = if button_type.is_some() { 15.0 } else { 18.0 };
            let given = child(n, "fontDescription", "fontDescription");
            if configuration.is_none() && nib.platform == Platform::Tvos {
                if given.is_some() {
                    return fail("a tvOS button's font is not supported by this ibtool");
                }
                values.push(("UIFont", tvos_button_font(nib)));
            } else if configuration.is_none() && matches!(button_type, Some(2..=5)) {
                if given.is_some() {
                    return fail("a system image button's font is not supported by this ibtool");
                }
            } else if configuration.is_none() {
                values.push(("UIFont", font(nib, given, Some(default_size))?));
            }
            // Its insets: top, left, bottom and right from the document's
            // minimum y and x and maximum y and x.
            if let Some(i) = children(n, "inset").find(|i| !["contentEdgeInsets", "titleEdgeInsets", "imageEdgeInsets"].contains(&i.attribute("key").unwrap_or(""))) {
                return fail(format!("a button's {} inset is not supported by this ibtool", i.attribute("key").unwrap_or("unkeyed")));
            }
            for (k, key) in [("contentEdgeInsets", "UIContentEdgeInsets"), ("titleEdgeInsets", "UITitleEdgeInsets"), ("imageEdgeInsets", "UIImageEdgeInsets")] {
                if let Some(i) = child(n, "inset", k) {
                    only_attributes(i, &[("key", None), ("minX", None), ("minY", None), ("maxX", None), ("maxY", None)])?;
                    let edge = |a: &str| number(attr(i, a)?);
                    values.push((key, doubles(&[edge("minY")?, edge("minX")?, edge("maxY")?, edge("maxX")?])));
                }
            }
            let configuration = match configuration {
                Some(c) => button_configuration(nib, c, id)?,
                None => Value::Nil,
            };
            // Its image insets top, left and bottom 0 and right the smallest
            // normal double (`DBL_MIN`).
            if legacy {
                values.push(("UIImageEdgeInsets", doubles(&[0.0, 0.0, 0.0, f64::MIN_POSITIVE])));
            }
            values.push(("UIButtonConfiguration", configuration));
            if n.attribute("customClass").is_some() {
                let class = runtime_class_name(n, scene.module, "UIButton")?;
                values.push(("UIClassName", nib.string(&class)));
                values.push(("UIOriginalClassName", nib.string("UIButton")));
                Object::new("UIClassSwapper", values)
            } else {
                Object::new("UIButton", values)
            }
        }
        "stackView" => {
            only_attributes(n, &[
                ("opaque", Some("NO")), ("contentMode", None), ("axis", None), ("distribution", None), ("alignment", None), ("key", None),
                ("clipsSubviews", Some("YES")), ("autoresizesSubviews", Some("NO")),
                // Interface Builder's alone, as a view's (two documents).
                ("placeholderIntrinsicWidth", None), ("placeholderIntrinsicHeight", None),
                ("spacing", None), ("spacingType", None), ("baselineRelativeArrangement", Some("YES")), ("layoutMarginsRelativeArrangement", Some("YES")),
                ("layoutMarginsFollowReadableWidth", Some("YES")), ("hidden", Some("YES")), ("insetsLayoutMarginsFromSafeArea", Some("NO")),
                ("customClass", None), ("customModule", None), ("customModuleProvider", None),
                ("translatesAutoresizingMaskIntoConstraints", Some("NO")), ("preservesSuperviewLayoutMargins", Some("YES")), ("id", None),
                ("tag", None), ("alpha", None), ("horizontalHuggingPriority", None), ("verticalHuggingPriority", None),
                ("horizontalCompressionResistancePriority", None), ("verticalCompressionResistancePriority", None), ("userInteractionEnabled", Some("NO")),
                ("fixedFrame", Some("YES")),
            ])?;
            // A fixed frame changes nothing when it has one (a corpus
            // storyboard), as other views'.
            if n.attribute("fixedFrame").is_some() && frame_node(n).is_none() {
                return fail("a stack view's fixed frame without a frame is not supported by this ibtool");
            }
            // As a table's header or footer view (one of the corpus's).
            if !matches!(n.attribute("key"), None | Some("tableHeaderView" | "tableFooterView")) {
                return fail(format!("a stack view as {} is not supported by this ibtool", n.attribute("key").unwrap_or("")));
            }
            only_children(n, &["rect", "autoresizingMask", "subviews", "edgeInsets", "directionalEdgeInsets", "color", "constraints", "userDefinedRuntimeAttributes", "viewLayoutGuide"])?;
            for g in children(n, "viewLayoutGuide") {
                subview_guide(scene, n, g, &name)?;
            }
            // An explicit horizontal axis is the default (fuzzed storyboards).
            if !matches!(n.attribute("axis"), None | Some("vertical" | "horizontal")) {
                return fail(format!("axis=\"{}\" on <stackView> is not supported by this ibtool", n.attribute("axis").unwrap_or("")));
            }
            let pairs = runtime_attributes(nib, n, &name)?;
            scene.pairs.extend(pairs.into_iter().map(|p| (name.clone(), p)));
            let vertical = n.attribute("axis") == Some("vertical");
            // An axis for a size class (two corpus storyboards), archived
            // when the device has it.
            let mut records = Vec::new();
            let mut archived = vertical;
            // Its spacing likewise (three corpus xibs and storyboards). One
            // with masks alone is its constraints' and subviews'.
            let mut spaced = Vec::new();
            let mut archived_spacing = None;
            for v in children(n, "variation").filter(|v| v.attribute("key") != Some("default")) {
                if v.attributes().any(|a| !matches!(a.name(), "key" | "axis" | "spacing")) {
                    return fail("a stack view's variation other than its axis or spacing is not supported by this ibtool");
                }
                // One of 0, the attribute's own default, counts as none (seven documents of our own).
                if let Some(s) = v.attribute("spacing").filter(|s| number(s) != Ok(0.0)) {
                    let traits = size_class_traits(attr(v, "key")?)?;
                    if traits_hold(&traits, device_size_classes(nib, n)?) {
                        archived_spacing = Some(number(s)?);
                    }
                    spaced.push((traits, nib.double_number(number(s)?)));
                }
                if v.attribute("axis").is_none() {
                    continue;
                }
                let axis = match v.attribute("axis") {
                    Some("vertical") => true,
                    Some("horizontal") => false,
                    _ => return fail("a stack view's variation other than its axis is not supported by this ibtool"),
                };
                let traits = size_class_traits(attr(v, "key")?)?;
                if traits_hold(&traits, device_size_classes(nib, n)?) {
                    archived = axis;
                }
                records.push((traits, nib.int_number(i64::from(axis))));
            }
            if !records.is_empty() {
                let default = nib.int_number(i64::from(vertical));
                record_attribute_variation(nib, attr(n, "id")?, &name, "axis", records, default)?;
            }
            if !spaced.is_empty() {
                if n.attribute("spacingType").is_some() {
                    return fail("a stack view's varied spacing beside a standard one is not supported by this ibtool");
                }
                let default = match n.attribute("spacing").map(number).transpose()? {
                    Some(0.0) => return fail("a stack view's varied spacing beside one of 0 is not supported by this ibtool"),
                    Some(s) => nib.double_number(s),
                    None => nib.int_number(0),
                };
                record_attribute_variation(nib, attr(n, "id")?, &name, "spacing", spaced, default)?;
            }
            let vertical = archived;
            let distribution = match n.attribute("distribution") {
                None | Some("fill") => 0,
                Some("fillEqually") => 1,
                Some("fillProportionally") => 2,
                Some("equalSpacing") => 3,
                Some("equalCentering") => 4,
                Some(other) => return fail(format!("stack view distribution {other} is not supported by this ibtool")),
            };
            // UIStackViewAlignment: leading and top are one value, trailing
            // and bottom another, whichever the axis.
            let alignment = match (n.attribute("alignment"), vertical) {
                (None | Some("fill"), _) => 0,
                (Some("leading" | "top"), _) => 1,
                (Some("firstBaseline"), false) => 2,
                (Some("center"), _) => 3,
                (Some("trailing" | "bottom"), _) => 4,
                (Some("lastBaseline"), false) => 5,
                (Some(other), _) => return fail(format!("stack view alignment {other} is not supported by this ibtool here")),
            };
            // Edge insets are its layout margins, which it then arranges
            // within, whatever its arrangement setting says; without them the
            // setting changes nothing.
            // Plain or directional (one probe), as other views' are.
            let own_margins = layout_margins(n)?;
            let mut arranged = Vec::new();
            for s in children(n, "subviews") {
                for c in s.children().filter(|c| c.is_element()) {
                    let outer = scene.parent.replace(name.clone());
                    let v = subview(nib, scene, c);
                    scene.parent = outer;
                    arranged.push(v?);
                }
            }
            let refs = arranged_names(&arranged);
            // An empty stack view has neither list (one probe).
            let empty = arranged.is_empty();
            if !empty {
                values.push(("UISubviews", nib.array("NSMutableArray", arranged)));
            }
            for c in children(n, "color") {
                if c.attribute("key") != Some("backgroundColor") {
                    return fail("stack view colours other than a background colour are not supported by this ibtool");
                }
                values.push(("UIBackgroundColor", color(nib, c)?));
            }
            values.push(("UIDeepDrawRect", Value::Bool(true)));
            // Opaque unless it says otherwise (Interface Builder writes NO
            // for one it adds: one of the corpus's).
            if n.attribute("opaque").is_none() {
                values.push(("UIOpaque", Value::Bool(true)));
            }
            hidden_and_tag(&mut values, n)?;
            // Not interactive after its hidden flag and tag, as a plain view (one
            // probe).
            if n.attribute("userInteractionEnabled").is_some() {
                values.push(("UIUserInteractionDisabled", Value::Bool(true)));
            }
            if n.attribute("autoresizesSubviews").is_none() {
                values.push(("UIAutoresizeSubviews", Value::Bool(true)));
            }
            values.extend(mask_key(nib, scene, n)?);
            alpha(&mut values, n)?;
            // A content mode other than scale to fill after its mask (a
            // corpus storyboard's bottom).
            let mode = content_mode(n.attribute("contentMode").unwrap_or("scaleToFill"))?;
            if mode != 0 {
                values.push(("UIContentMode", Value::Int(mode)));
            }
            if n.attribute("clipsSubviews").is_some() {
                values.push(("UIClipsToBounds", Value::Bool(true)));
            }
            if does_not_translate(scene, n) {
                values.push(("UIViewDoesNotTranslateAutoresizingMaskIntoConstraints", Value::Bool(true)));
            }
            if let Some(own) = own_constraints(nib, scene, n, &name)? {
                values.push(("UIViewAutolayoutConstraints", own));
            }
            // Its hugging, then its compression resistance, each when given
            // (nine probes).
            given_hugging(nib, &mut values, n);
            compression_resistance(nib, &mut values, n);
            // Its own safe-area guide in use, as a plain view's (20
            // probes, in root views and in cells, iOS and tvOS).
            if let Some(at) = scene.layout_guides.iter().position(|g| g.0 == name) {
                if n.attributes().any(|a| a.name().ends_with("HuggingPriority") || a.name().ends_with("CompressionResistancePriority")) {
                    return fail("a stack view's priorities beside its safe-area guide in use are not supported by this ibtool");
                }
                let (_, guide) = scene.layout_guides.remove(at);
                values.push(("UIViewLayoutGuides", nib.array("NSMutableArray", vec![guide])));
            }
            margins_or(&mut values, n, Some(([0.0; 4], false)))?;
            values.push(("UIViewSemanticContentAttribute", Value::Int(0)));
            nib.large_content(&mut values);
            if !empty {
                values.push(("UIStackViewArrangedSubviews", nib.array("NSArray", refs)));
            }
            values.push(("UIStackViewAxis", Value::Int(vertical as i64)));
            values.push(("UIStackViewDistribution", Value::Int(distribution)));
            values.push(("UIStackViewAlignment", Value::Int(alignment)));
            // The standard spacing is archived as the least normal float,
            // whatever the spacing (UIStackViewSpacingUseSystem; three
            // probes, from iOS 11).
            let spacing = match n.attribute("spacingType") {
                Some("standard") => f32::MIN_POSITIVE as f64,
                None => archived_spacing.map_or_else(|| n.attribute("spacing").map_or(Ok(0.0), number), Ok)?,
                Some(other) => return fail(format!("spacingType=\"{other}\" on <stackView> is not supported by this ibtool")),
            };
            values.push(("UIStackViewSpacing", Value::Double(spacing)));
            values.push(("UIStackViewBaselineRelative", Value::Bool(n.attribute("baselineRelativeArrangement").is_some())));
            values.push(("UIStackViewLayoutMarginsRelative", Value::Bool(own_margins.is_some())));
            // A custom class is swapped in, last (one probe).
            if n.attribute("customClass").is_some() {
                let class = runtime_class_name(n, scene.module, "UIStackView")?;
                values.push(("UIClassName", nib.string(&class)));
                values.push(("UIOriginalClassName", nib.string("UIStackView")));
                Object::new("UIClassSwapper", values)
            } else {
                Object::new("UIStackView", values)
            }
        }
        "view" | "containerView" | "scrollView" | "arskView" => {
            // A container view is a plain view its embed segue fills; a
            // scroll view one with the scrolling values tables have; ARKit's
            // SpriteKit view one with SKView's (a corpus storyboard).
            let container = n.has_tag_name("containerView");
            let scroll = n.has_tag_name("scrollView");
            let arsk = n.has_tag_name("arskView");
            if arsk && (children(n, "subviews").next().is_some() || f.x != 0.0 || f.y != 0.0) {
                return fail("an ARSKView with subviews or away from its superview's origin is not supported by this ibtool");
            }
            if !scroll && SCROLLING.iter().any(|a| n.attribute(*a).is_some()) {
                return fail("scrolling attributes on a <view> are not supported by this ibtool");
            }
            if container {
                // Its placeholder's intrinsic size is Interface Builder's alone.
                only_attributes(n, &[
                    ("opaque", Some("NO")), ("contentMode", Some("scaleToFill")), ("translatesAutoresizingMaskIntoConstraints", Some("NO")),
                    ("insetsLayoutMarginsFromSafeArea", Some("NO")), ("placeholderIntrinsicWidth", None), ("placeholderIntrinsicHeight", None),
                    ("customClass", None), ("customModule", None), ("customModuleProvider", None), ("id", None), ("hidden", Some("YES")),
                    ("horizontalCompressionResistancePriority", None), ("verticalCompressionResistancePriority", None),
                    // As a plain view's (corpus storyboards').
                    ("horizontalHuggingPriority", None), ("verticalHuggingPriority", None), ("clearsContextBeforeDrawing", Some("NO")),
                    ("layoutMarginsFollowReadableWidth", Some("YES")), ("userInteractionEnabled", Some("NO")), ("clipsSubviews", Some("YES")),
                ])?;
                only_children(n, &["rect", "autoresizingMask", "color", "constraints", "connections", "userDefinedRuntimeAttributes"])?;
                let pairs = runtime_attributes(nib, n, &name)?;
                scene.pairs.extend(pairs.into_iter().map(|p| (name.clone(), p)));
                let segues: Vec<Node> = children(n, "connections").flat_map(|c| c.children().filter(|c| c.is_element())).collect();
                // Without an embed segue, it is a plain view (a corpus
                // storyboard's two, one of a custom class).
                match segues[..] {
                    [] => {}
                    [sg] if sg.has_tag_name("segue") && sg.attribute("kind") == Some("embed") => {
                        let placeholder = format!("upstream segue {}", scene.segues.len());
                        scene.segues.push(attr(sg, "id")?.to_string());
                        scene.containers.push((placeholder, name.clone()));
                    }
                    _ => return fail("a container view's connections other than one embed segue are not supported by this ibtool"),
                }
            } else {
                // A table's header and footer views are its subviews.
                only_attributes(n, &[
                    ("key", None), ("opaque", Some("NO")), ("clipsSubviews", Some("YES")), ("contentMode", None), ("fixedFrame", Some("YES")),
                    ("translatesAutoresizingMaskIntoConstraints", Some("NO")), ("alpha", None), ("hidden", Some("YES")), ("tag", None),
                    ("userInteractionEnabled", Some("NO")), ("multipleTouchEnabled", Some("YES")), ("clearsContextBeforeDrawing", Some("NO")),
                    ("preservesSuperviewLayoutMargins", Some("YES")), ("insetsLayoutMarginsFromSafeArea", Some("NO")), ("restorationIdentifier", None),
                    ("layoutMarginsFollowReadableWidth", Some("YES")), ("customClass", None), ("customModule", None), ("customModuleProvider", None), ("id", None),
                    ("showsHorizontalScrollIndicator", Some("NO")), ("showsVerticalScrollIndicator", Some("NO")), ("alwaysBounceVertical", Some("YES")),
                    ("alwaysBounceHorizontal", Some("YES")), ("pagingEnabled", Some("YES")), ("bouncesZoom", Some("NO")),
                    ("directionalLockEnabled", Some("YES")), ("minimumZoomScale", None), ("maximumZoomScale", None), ("autoresizesSubviews", Some("NO")),
                    ("bounces", Some("NO")), ("scrollEnabled", Some("NO")), ("delaysContentTouches", Some("NO")), ("canCancelContentTouches", Some("NO")),
                    ("keyboardDismissMode", None), ("indicatorStyle", None), ("contentInsetAdjustmentBehavior", None),
                    // Its placeholder intrinsic size is Interface Builder's
                    // alone (one probe).
                    ("placeholderIntrinsicWidth", None), ("placeholderIntrinsicHeight", None),
                    ("horizontalHuggingPriority", None), ("verticalHuggingPriority", None), ("horizontalCompressionResistancePriority", None),
                    ("verticalCompressionResistancePriority", None),
                ])?;
                if scroll && n.attribute("key").is_some() {
                    return fail("a scroll view as a table's header or footer view is not supported by this ibtool");
                }
                // A navigation item's title view, or a bar button item's
                // custom view, too (four probes).
                let item = |tag: &str| n.parent_element().is_some_and(|p| p.has_tag_name(tag));
                let keyed = match n.attribute("key") {
                    None | Some("tableHeaderView" | "tableFooterView") => true,
                    Some("titleView") => item("navigationItem"),
                    Some("customView") => item("barButtonItem"),
                    Some(_) => false,
                };
                if !keyed {
                    return fail(format!("key=\"{}\" on <view> is not supported by this ibtool", n.attribute("key").unwrap_or("")));
                }
                only_children(n, &[
                    "rect", "autoresizingMask", "color", "subviews", "constraints", "connections", "edgeInsets", "directionalEdgeInsets",
                    "userDefinedRuntimeAttributes", "accessibility", "viewLayoutGuide",
                ])?;
                // Its own safe-area guide, which no constraint uses, is only
                // listed among the objects (two probes); one in use is
                // refused.
                // A scroll view's content and frame guides are placeholders
                // in its turn whether or not constraints use them (three
                // probes).
                for g in children(n, "viewLayoutGuide").filter(|g| scroll && matches!(g.attribute("key"), Some("contentLayoutGuide" | "frameLayoutGuide"))) {
                    only_attributes(g, &[("key", None), ("id", None)])?;
                    let identifier = if g.attribute("key") == Some("contentLayoutGuide") { "UIScrollView-contentLayoutGuide" } else { "UIScrollView-frameLayoutGuide" };
                    scene.scroll_guides.push((attr(g, "id")?.to_string(), identifier, name.clone()));
                    scene.unused_guides.push(name.clone());
                }
                let own = |g: &Node| scroll && matches!(g.attribute("key"), Some("contentLayoutGuide" | "frameLayoutGuide"));
                for g in children(n, "viewLayoutGuide").filter(|g| !own(g)) {
                    subview_guide(scene, n, g, &name)?;
                }
                view_connections(scene, n, &name)?;
                let pairs = runtime_attributes(nib, n, &name)?;
                scene.pairs.extend(pairs.into_iter().map(|p| (name.clone(), p)));
                accessibility(nib, scene, n, &name)?;
            }
            let mut inner = Vec::new();
            for s in children(n, "subviews") {
                for c in s.children().filter(|c| c.is_element()) {
                    let outer = scene.parent.replace(name.clone());
                    let v = subview(nib, scene, c);
                    scene.parent = outer;
                    inner.push(v?);
                }
            }
            if !inner.is_empty() {
                values.push(("UISubviews", nib.array("NSMutableArray", inner)));
            }
            for c in children(n, "color") {
                if c.attribute("key") != Some("backgroundColor") {
                    return fail("view colours other than a background colour are not supported by this ibtool");
                }
                values.push(("UIBackgroundColor", color(nib, c)?));
            }
            values.push(("UIDeepDrawRect", Value::Bool(true)));
            if n.attribute("opaque").is_none() {
                values.push(("UIOpaque", Value::Bool(true)));
            }
            hidden_and_tag(&mut values, n)?;
            if n.attribute("userInteractionEnabled").is_some() {
                values.push(("UIUserInteractionDisabled", Value::Bool(true)));
            }
            if n.attribute("multipleTouchEnabled").is_some() {
                values.push(("UIMultipleTouchEnabled", Value::Bool(true)));
            }
            // Not autoresizing its subviews leaves the key out (one probe).
            if n.attribute("autoresizesSubviews").is_none() {
                values.push(("UIAutoresizeSubviews", Value::Bool(true)));
            }
            values.extend(mask_key(nib, scene, n)?);
            alpha(&mut values, n)?;
            if n.attribute("clearsContextBeforeDrawing").is_some() {
                values.push(("UIClearsContextBeforeDrawing", Value::Bool(false)));
            }
            let mode = content_mode(n.attribute("contentMode").unwrap_or("scaleToFill"))?;
            if mode != 0 {
                values.push(("UIContentMode", Value::Int(mode)));
            }
            if n.attribute("clipsSubviews").is_some() {
                values.push(("UIClipsToBounds", Value::Bool(true)));
            }
            if does_not_translate(scene, n) {
                values.push(("UIViewDoesNotTranslateAutoresizingMaskIntoConstraints", Value::Bool(true)));
            }
            if let Some(own) = own_constraints(nib, scene, n, &name)? {
                values.push(("UIViewAutolayoutConstraints", own));
            }
            // Its own safe-area guide in use, defined by a constraint above.
            if let Some(at) = scene.layout_guides.iter().position(|g| g.0 == name) {
                let (_, guide) = scene.layout_guides.remove(at);
                values.push(("UIViewLayoutGuides", nib.array("NSMutableArray", vec![guide])));
            }
            // Its hugging and compression resistance when given, after its
            // constraint keys and before its margins (six probes); beside a
            // restoration identifier or scrolling they aren't established.
            let priorities = ["horizontalHuggingPriority", "verticalHuggingPriority", "horizontalCompressionResistancePriority", "verticalCompressionResistancePriority"];
            if priorities.iter().any(|p| n.attribute(*p).is_some()) {
                if n.attribute("restorationIdentifier").is_some() || scroll {
                    return fail("a view's hugging or compression resistance beside a restoration identifier or scrolling is not supported by this ibtool");
                }
                given_hugging(nib, &mut values, n);
                compression_resistance(nib, &mut values, n);
            }
            margins(&mut values, n)?;
            restoration_identifier(nib, &mut values, n);
            values.push(("UIViewSemanticContentAttribute", Value::Int(0)));
            nib.large_content(&mut values);
            if scroll {
                scroll_values(&mut values, n)?;
            }
            // SKView's own values: its frame (at the origin: whether it is
            // the frame or the bounds isn't established), an empty info
            // dictionary, no scene, 60 frames a second, asynchronous,
            // culling nodes it doesn't show.
            if arsk {
                let info = nib.array("NSMutableDictionary", Vec::new());
                values.extend([
                    ("_version", Value::Int(1)),
                    ("_frame", doubles(&[0.0, 0.0, f.w, f.h])),
                    ("_info", info),
                    ("_scene", Value::Nil),
                    ("_preferredFramesPerSecond", Value::Int(60)),
                    ("_paused", Value::Bool(false)),
                    ("_asynchronous", Value::Bool(true)),
                    ("_allowsTransparency", Value::Bool(false)),
                    ("_ignoresSiblingOrder", Value::Bool(false)),
                    ("_shouldCullNonVisibleNodes", Value::Bool(true)),
                ]);
            }
            let original = if scroll { "UIScrollView" } else if arsk { "ARSKView" } else { "UIView" };
            // A custom class is swapped in for the view when it loads.
            if n.attribute("customClass").is_some() {
                let class = runtime_class_name(n, scene.module, original)?;
                values.push(("UIClassName", nib.string(&class)));
                values.push(("UIOriginalClassName", nib.string(original)));
                Object::new("UIClassSwapper", values)
            } else {
                if n.attribute("customModule").is_some() || n.attribute("customModuleProvider").is_some_and(|p| !p.is_empty()) {
                    return fail("a custom module without a custom class is not supported by this ibtool");
                }
                Object::new(original, values)
            }
        }
        "switch" | "slider" | "stepper" | "activityIndicatorView" | "progressView" | "pageControl" => simple_control(nib, scene, n, &name, &f, values)?,
        "imageView" => {
            only_attributes(n, &[
                ("clipsSubviews", Some("YES")), ("userInteractionEnabled", Some("NO")), ("contentMode", None),
                ("horizontalHuggingPriority", None), ("verticalHuggingPriority", None), ("image", None),
                ("translatesAutoresizingMaskIntoConstraints", Some("NO")), ("customClass", None), ("customModule", None), ("customModuleProvider", None),
                ("hidden", Some("YES")), ("tag", None), ("alpha", None), ("horizontalCompressionResistancePriority", None),
                ("verticalCompressionResistancePriority", None), ("adjustsImageSizeForAccessibilityContentSizeCategory", Some("YES")),
                ("fixedFrame", Some("YES")), ("catalog", Some("system")), ("id", None), ("insetsLayoutMarginsFromSafeArea", Some("NO")), ("layoutMarginsFollowReadableWidth", Some("YES")), ("preservesSuperviewLayoutMargins", Some("YES")),
                ("opaque", Some("NO")), ("multipleTouchEnabled", Some("YES")), ("autoresizesSubviews", Some("NO")),
                // Its placeholder's intrinsic size is Interface Builder's
                // alone (a corpus storyboard, with and without it).
                ("placeholderIntrinsicWidth", None), ("placeholderIntrinsicHeight", None),
                ("clearsContextBeforeDrawing", Some("NO")),
            ])?;
            only_children(n, &["rect", "autoresizingMask", "color", "constraints", "connections", "userDefinedRuntimeAttributes", "accessibility", "imageReference", "preferredSymbolConfiguration"])?;
            // An image reference naming only its image is the `image`
            // attribute (one probe).
            let reference = child(n, "imageReference", "image");
            let image = n.attribute("image");
            if children(n, "imageReference").count() > usize::from(reference.is_some()) || (reference.is_some() && (image.is_some() || n.attribute("catalog").is_some())) {
                return fail("an image view's image reference beside its image or other references is not supported by this ibtool");
            }
            view_connections(scene, n, &name)?;
            let pairs = runtime_attributes(nib, n, &name)?;
            scene.pairs.extend(pairs.into_iter().map(|p| (name.clone(), p)));
            accessibility(nib, scene, n, &name)?;

            // Any of UIViewContentMode's but topLeft (ten probes).
            let content_mode = content_mode(attr(n, "contentMode")?)?;
            let mut tint = None;
            for c in children(n, "color") {
                match c.attribute("key") {
                    Some("backgroundColor") => values.push(("UIBackgroundColor", color(nib, c)?)),
                    Some("tintColor") => tint = Some(color(nib, c)?),
                    _ => return fail("image view colours other than a background or tint colour are not supported by this ibtool"),
                }
            }
            values.push(("UIDeepDrawRect", Value::Bool(true)));
            // Not opaque, it leaves `UIOpaque` out; multiple touch before
            // the autoresizing keys (Flutter's accessibility launch screen).
            if n.attribute("opaque").is_none() && child(n, "preferredSymbolConfiguration", "preferredSymbolConfiguration").is_none() {
                values.push(("UIOpaque", Value::Bool(true)));
            }
            hidden_and_tag(&mut values, n)?;
            if n.attribute("userInteractionEnabled").is_some() {
                values.push(("UIUserInteractionDisabled", Value::Bool(true)));
            }
            if n.attribute("multipleTouchEnabled").is_some() {
                values.push(("UIMultipleTouchEnabled", Value::Bool(true)));
            }
            // Left out when it doesn't (one probe).
            if n.attribute("autoresizesSubviews").is_none() {
                values.push(("UIAutoresizeSubviews", Value::Bool(true)));
            }
            values.extend(mask_key(nib, scene, n)?);
            // After the autoresizing keys, as a toolbar's (one probe).
            if n.attribute("clearsContextBeforeDrawing").is_some() {
                values.push(("UIClearsContextBeforeDrawing", Value::Bool(false)));
            }
            alpha(&mut values, n)?;
            if content_mode != 0 {
                values.push(("UIContentMode", Value::Int(content_mode)));
            }
            if n.attribute("clipsSubviews").is_some() {
                values.push(("UIClipsToBounds", Value::Bool(true)));
            }
            if let Some(tint) = tint {
                values.push(("UITintColor", tint));
            }
            if does_not_translate(scene, n) {
                values.push(("UIViewDoesNotTranslateAutoresizingMaskIntoConstraints", Value::Bool(true)));
            }
            if let Some(own) = own_constraints(nib, scene, n, &name)? {
                values.push(("UIViewAutolayoutConstraints", own));
            }
            given_hugging(nib, &mut values, n);
            // Compression resistance, each 750 unless given (one probe).
            let resistance = (n.attribute("horizontalCompressionResistancePriority"), n.attribute("verticalCompressionResistancePriority"));
            if resistance != (None, None) {
                let (h, v) = (resistance.0.unwrap_or("750"), resistance.1.unwrap_or("750"));
                values.push(("UIViewContentCompressionResistancePriority", nib.string(&format!("{{{h}, {v}}}"))));
            }
            margins(&mut values, n)?;
            values.push(("UIViewSemanticContentAttribute", Value::Int(0)));
            nib.large_content(&mut values);
            if let Some(image) = image {
                values.push(("UIImage", nib.image_in(image, n.attribute("catalog"))?));
            } else if let Some(r) = reference {
                values.push(("UIImage", nib.image_reference(r)?));
            }
            // One probe.
            if n.attribute("adjustsImageSizeForAccessibilityContentSizeCategory").is_some() {
                values.push(("UIAdjustsImageSizeForAccessibilityContentSizeCategory", Value::Bool(true)));
            }
            if let Some(c) = children(n, "preferredSymbolConfiguration").next() {
                if image.is_none() && reference.is_none() {
                    return fail("an image view's symbol configuration without an image is not supported by this ibtool");
                }
                values.push(("UIPreferredSymbolConfiguration", symbol_configuration(nib, c)?));
            }
            if n.attribute("customClass").is_some() {
                let class = runtime_class_name(n, scene.module, "UIImageView")?;
                values.push(("UIClassName", nib.string(&class)));
                values.push(("UIOriginalClassName", nib.string("UIImageView")));
                Object::new("UIClassSwapper", values)
            } else {
                Object::new("UIImageView", values)
            }
        }
        other => return fail(format!("<{other}> is not supported by this ibtool")),
    };
    Ok(Value::New(object.named(name)))
}

/// References to the views just built, in order.
fn arranged_names(views: &[Value]) -> Vec<Value> {
    views
        .iter()
        .map(|v| match v {
            Value::New(o) => reference(o.name.clone().expect("subviews are named")),
            _ => unreachable!("subviews are new objects"),
        })
        .collect()
}

/// The size Xcode lays a root view out at for a `<device>`, whatever the
/// view's frame says, or None for ids it doesn't know, where the frame is
/// used: measured per id and orientation (docs/clean-room/ibtool.md). Ids
/// not measured are refused.
fn device_size(platform: Platform, id: &str, orientation: &str) -> Result<Option<(f64, f64)>, String> {
    const PORTRAIT: [(&str, f64, f64); 17] = [
        ("retina4_0", 320.0, 568.0), ("retina4_7", 375.0, 667.0), ("retina5_5", 414.0, 736.0), ("retina5_9", 375.0, 812.0),
        ("retina6_0", 390.0, 844.0), ("retina6_1", 414.0, 896.0), ("retina6_12", 393.0, 852.0), ("retina6_3", 402.0, 874.0),
        ("retina6_5", 414.0, 896.0), ("retina6_7", 430.0, 932.0), ("retina6_9", 440.0, 956.0), ("ipad7_9", 744.0, 1133.0),
        ("ipad9_7", 768.0, 1024.0), ("ipad10_2", 810.0, 1080.0), ("ipad10_9rounded", 820.0, 1180.0),
        ("ipad11_0rounded", 834.0, 1210.0), ("ipad12_9rounded", 1024.0, 1366.0),
    ];
    // Laid out the same whichever the orientation.
    const FIXED: [&str; 2] = ["retina3_5", "retina6_72"];
    // Not known to Xcode's ibtool: the view's frame is used.
    const UNKNOWN: [&str; 5] = ["retina5_4", "ipad10_5", "ipad12_9", "ipad8_3rounded", "ipad13_0rounded"];
    if orientation != "portrait" && orientation != "landscape" {
        return fail(format!("device orientation {orientation} is not supported by this ibtool"));
    }
    if platform == Platform::Tvos {
        return match (id, orientation) {
            ("appleTV", "landscape") => Ok(Some((1920.0, 1080.0))),
            ("appleTV4K", _) => Ok(None),
            _ => fail(format!("device {id} ({orientation}) is not supported by this ibtool")),
        };
    }
    if FIXED.contains(&id) {
        return Ok(Some((393.0, 852.0)));
    }
    if UNKNOWN.contains(&id) {
        return Ok(None);
    }
    let &(_, w, h) = PORTRAIT.iter().find(|(d, ..)| *d == id).ok_or_else(|| format!("device {id} is not supported by this ibtool"))?;
    Ok(Some(if orientation == "landscape" { (h, w) } else { (w, h) }))
}

/// How deep `id` is in `container`: 1 for its subviews, 2 for theirs, and
/// so on; 1 for anything that isn't a subview (a layout guide).
fn view_depth(container: Node, id: &str) -> usize {
    container.descendants().find(|d| d.is_element() && d.attribute("id") == Some(id))
        .map_or(1, |leaf| leaf.ancestors().take_while(|a| *a != container).filter(|a| a.has_tag_name("subviews")).count().max(1))
}

/// A view nested in plain, stack or scroll views inside `container`: its
/// origin in `container`'s coordinates, its outermost holder where it is laid
/// out, as a root view's nested views are placed (refused if being laid out
/// resizes that holder).
fn nested_origin(container: Node, id: &str) -> Result<Frame, String> {
    let nested = || format!("a subview's constraints on {id} are not supported by this ibtool");
    let leaf = container.descendants().find(|d| d.is_element() && d.attribute("id") == Some(id)).ok_or_else(nested)?;
    let (mut x, mut y, mut v) = (0.0, 0.0, leaf);
    while v != container {
        let parent = if v.has_tag_name("tableViewCellContentView") { v.parent() } else { v.parent().filter(|p| p.has_tag_name("subviews")).and_then(|p| p.parent()) }.ok_or_else(nested)?;
        let f = if parent == container {
            let (laid, document) = (subview_frame(v)?, frame(v)?);
            if (laid.w, laid.h) != (document.w, document.h) {
                return fail(nested());
            }
            laid
        } else {
            frame(v)?
        };
        (x, y) = (x + f.x, y + f.y);
        v = parent;
    }
    let f = frame(leaf)?;
    Ok(Frame { x, y, w: f.w, h: f.h })
}

/// Where an id comes among others: whole numbers first (Interface Builder's
/// old ids), by value, then the rest, byte by byte (36 probes, of views and
/// of constraints, in a root view and in another).
fn id_order(id: &str) -> (bool, u64, &str) {
    match id.parse::<u64>() {
        Ok(n) if id.bytes().all(|b| b.is_ascii_digit()) => (false, n, id),
        _ => (true, 0, id),
    }
}

/// `constraint_key`s' order: their groups by id, then the kind and the
/// attributes.
fn constraint_order(a: &(&str, u8, [usize; 4]), b: &(&str, u8, [usize; 4])) -> std::cmp::Ordering {
    id_order(a.0).cmp(&id_order(b.0)).then((a.1, a.2).cmp(&(b.1, b.2)))
}

/// Where Xcode puts a root view's constraint (docs/clean-room/ibtool.md):
/// grouped by the item other than the root view, or the first item between
/// siblings, the groups by where their item is (below); in a group,
/// constraints to a view deeper than the root's subviews (`nested` second
/// items, with their depth) first, the deepest first (eleven probes and a
/// corpus storyboard), then those with the root view, then those between
/// siblings. Those with the root view go by kind (horizontal centres,
/// vertical centres, left and right edges, horizontal edges with a leading
/// or trailing one, then the rest), then by first and second attribute in
/// one order, where leading ties with left and trailing with right, and
/// between a leading and a trailing edge the one whose root view's edge is
/// trailing first (a 272-constraint probe and 40 random ones). Those to
/// deeper views and between siblings go by first and second attribute in
/// another order. Equal keys are ordered by `order_ties`.
fn constraint_key<'a>(root: &str, first: &'a str, a1: &str, second: &'a str, a2: &str, nested: Option<usize>) -> Result<(&'a str, u8, [usize; 4]), String> {
    // The last baseline (`baseline`) after the first (three probes).
    const SIBLINGS: [&str; 20] = [
        "centerXWithinMargins", "centerX", "rightMargin", "leftMargin", "right", "left", "trailingMargin", "leadingMargin", "trailing", "leading",
        "centerYWithinMargins", "centerY", "topMargin", "bottomMargin", "bottom", "top", "firstBaseline", "baseline", "width", "height",
    ];
    // To a deeper view, the horizontal ones and then the vertical ones (100
    // random xibs).
    const DEEPER: [&str; 20] = [
        "centerXWithinMargins", "centerX", "rightMargin", "leftMargin", "right", "left", "trailingMargin", "leadingMargin", "trailing", "leading", "width",
        "centerYWithinMargins", "centerY", "topMargin", "bottomMargin", "bottom", "top", "firstBaseline", "baseline", "height",
    ];
    let rank = |order: &[&str], a: &str| order.iter().position(|o| *o == a).ok_or_else(|| format!("constraints on {a} are not supported by this ibtool"));
    let axis = |a: &str| match a {
        "leading" | "trailing" | "centerX" | "left" | "right" | "leadingMargin" | "trailingMargin" | "leftMargin" | "rightMargin"
        | "centerXWithinMargins" => 0,
        "top" | "bottom" | "centerY" | "topMargin" | "bottomMargin" | "centerYWithinMargins" | "firstBaseline" | "baseline" => 1,
        _ => 2,
    };
    // A subview's width and the root view's height (or the other way
    // round), only that way: with the root view first, Xcode leaves the
    // constraint out (twelve probes).
    let sizes = axis(a1) == 2 && axis(a2) == 2 && second == root;
    if a1 != a2 && (axis(a1) != axis(a2) || axis(a1) == 2) && !sizes {
        return fail(format!("constraints between {a1} and {a2} are not supported by this ibtool"));
    }
    // Xcode rewrites a left or right edge tied to a leading or trailing one.
    let absolute = |a: &str| ["left", "right", "leftMargin", "rightMargin"].contains(&a);
    let directional = |a: &str| ["leading", "trailing", "leadingMargin", "trailingMargin"].contains(&a);
    if (absolute(a1) && directional(a2)) || (directional(a1) && absolute(a2)) {
        return fail(format!("constraints between {a1} and {a2} are not supported by this ibtool"));
    }
    let (group, kind, attributes) = if first == root || second == root {
        (if first == root { second } else { first }, 1, with_root_key(a1, a2, first == root)?)
    } else {
        match nested {
            Some(depth) => (first, 0, [usize::MAX - depth, rank(&DEEPER, a1)?, rank(&DEEPER, a2)?, 0]),
            None => (first, 2, [rank(&SIBLINGS, a1)?, rank(&SIBLINGS, a2)?, 0, 0]),
        }
    };
    Ok((group, kind, attributes))
}

/// Puts constraints of the same key (the same first item and attributes,
/// differing in their second items, all siblings or the `guides`, as their
/// ties measure them) in Xcode's order: by the length of the line Interface
/// Builder draws for each, the longest first (docs/clean-room/ibtool.md).
/// An alignment (both attributes the same edge or centre) without a constant,
/// or any constraint whose edges meet in the frames, is drawn along the edge
/// across both views, as long as their frames' span across it; any other
/// constraint between the two edges, as long as the distance between them
/// (whatever its constant); equal widths or heights between the two views'
/// centres. Probes of 380 scenes, with random frames and constants, ids and
/// document and subview orders, and edges 0 to 10 apart.
/// Equal lengths go by where the line is, further down or right first (an
/// edge's line by its middle, a gap's by the middle of where the frames
/// overlap), then by id, as do gaps whose frames don't overlap and equal
/// widths or heights at equal distances; centres by those frames from the
/// bottom, then from the right (19 probes). Twelve probes and 19 corpus
/// files. Lines of different kinds that tie, lengths within a point of each
/// other, edges less than a point apart, multipliers and margins are
/// refused. Before the length come the priority, lowest first, and the
/// relation: less than or equal, greater than or equal, then equal (100
/// probe scenes), and so for the same items twice or more (100 more); the
/// same two items, a view and one inside it, whatever their frames and
/// constants, by id.
fn order_ties<'a, 'i, T>(v: &mut [T], of: impl Fn(&T) -> ((&'a str, u8, [usize; 4]), Node<'a, 'i>), siblings: &[Node<'a, 'i>], guides: &[(&str, Frame)]) -> Result<(), String> {
    let unstable = || fail("two constraints Xcode orders unstably (the same items and attributes) are not supported by this ibtool");
    // An attribute's axis (0 horizontal, 1 vertical) and where along it
    // (0 the frame's start, 1 its end).
    let edge = |a: &str| match a {
        "leading" | "left" => Some((0, 0.0)),
        "trailing" | "right" => Some((0, 1.0)),
        "centerX" => Some((0, 0.5)),
        "top" => Some((1, 0.0)),
        "bottom" => Some((1, 1.0)),
        "centerY" => Some((1, 0.5)),
        _ => None,
    };
    let along = |f: &Frame, axis: usize| if axis == 0 { (f.x, f.w) } else { (f.y, f.h) };
    let item = |id: Option<&str>| -> Result<Option<Frame>, String> {
        let Some(id) = id else { return Ok(None) };
        if let Some((_, f)) = guides.iter().find(|g| g.0 == id) {
            return Ok(Some(*f));
        }
        if let Some(s) = siblings.iter().find(|s| s.attribute("id") == Some(id)) {
            return subview_frame(*s).map(Some);
        }
        // A view nested in one: its frame in their parent's coordinates,
        // the frames between added up (a corpus storyboard).
        for s in siblings {
            let Some(leaf) = s.descendants().find(|d| d.is_element() && d.attribute("id") == Some(id) && d.parent().is_some_and(|p| p.has_tag_name("subviews"))) else { continue };
            let mut f = frame(leaf)?;
            let mut v = leaf.parent().and_then(|p| p.parent());
            while let Some(p) = v {
                if p == *s {
                    let o = subview_frame(*s)?;
                    (f.x, f.y) = (f.x + o.x, f.y + o.y);
                    return Ok(Some(f));
                }
                if !p.parent().is_some_and(|q| q.has_tag_name("subviews")) {
                    return Ok(None);
                }
                let o = frame(p)?;
                (f.x, f.y) = (f.x + o.x, f.y + o.y);
                v = p.parent().and_then(|q| q.parent());
            }
        }
        Ok(None)
    };
    let mut start = 0;
    while start < v.len() {
        let key = of(&v[start]).0;
        let end = start + v[start..].iter().take_while(|t| of(t).0 == key).count();
        if end - start > 1 {
            let mut run = Vec::new();
            for t in &v[start..end] {
                let c = of(t).1;
                // Multipliers don't move a size's line (three probes); others'
                // weren't probed.
                let sized = c.attribute("firstAttribute") == c.attribute("secondAttribute") && matches!(c.attribute("firstAttribute"), Some("width" | "height"));
                if c.attribute("multiplier").is_some() && !sized {
                    return unstable();
                }
                let priority = c.attribute("priority").map_or(Ok(1000.0), str::parse::<f64>).map_err(|_| "a constraint's priority is not a number")?;
                let relation = match c.attribute("relation") {
                    Some("lessThanOrEqual") => 0,
                    Some("greaterThanOrEqual") => 1,
                    None => 2,
                    Some(other) => return fail(format!("the constraint relation {other} is not supported by this ibtool")),
                };
                let constant = c.attribute("constant").map_or(Ok(0.0), str::parse::<f64>).map_err(|_| "a constraint's constant is not a number")?;
                let (a1, a2) = (c.attribute("firstAttribute").unwrap_or(""), c.attribute("secondAttribute").unwrap_or(""));
                let id = c.attribute("id").unwrap_or("");
                let second = c.attribute("secondItem").unwrap_or("");
                let (Some(f), Some(s)) = (item(c.attribute("firstItem"))?, item(c.attribute("secondItem"))?) else {
                    // The same two items again, either way round (the
                    // holding view an absent item): by id, whatever their
                    // frames and constants (four corpus files; 30 probes of
                    // a view and its subview with two to four constants).
                    let pair = |o: Node<'a, 'i>| {
                        let holder = o.parent().and_then(|p| p.parent()).and_then(|h| h.attribute("id"));
                        let mut items = [o.attribute("firstItem").or(holder), o.attribute("secondItem").or(holder)];
                        items.sort();
                        items
                    };
                    let first = pair(of(&v[start]).1);
                    let again = v[start..end].iter().all(|t| pair(of(t).1) == first);
                    if !again {
                        return unstable();
                    }
                    run.push(Tied { priority, relation, length: 0.0, line: None, across: false, id, second: "", frame: Frame { x: 0.0, y: 0.0, w: 0.0, h: 0.0 } });
                    continue;
                };
                // Equal widths or heights: drawn between the two views'
                // centres, the farthest first (three corpus files).
                if a1 == a2 && (a1 == "width" || a1 == "height") && constant == 0.0 {
                    let centre = |f: &Frame| (f.x + f.w / 2.0, f.y + f.h / 2.0);
                    let ((x1, y1), (x2, y2)) = (centre(&f), centre(&s));
                    run.push(Tied { priority, relation, length: ((x1 - x2).powi(2) + (y1 - y2).powi(2)).sqrt(), line: None, across: false, id, second, frame: s });
                    continue;
                }
                let (Some((axis, p1)), Some((axis2, p2))) = (edge(a1), edge(a2)) else { return unstable() };
                if axis != axis2 {
                    return unstable();
                }
                let ((a, al), (b, bl)) = (along(&f, axis), along(&s, axis));
                let gap = (a + p1 * al - (b + p2 * bl)).abs();
                let ((ca, cal), (cb, cbl)) = (along(&f, 1 - axis), along(&s, 1 - axis));
                let (length, line, across) = if (a1 == a2 && constant == 0.0) || gap == 0.0 {
                    // Drawn along the edge, across both frames: where its
                    // middle is.
                    let (lo, hi) = (ca.min(cb), (ca + cal).max(cb + cbl));
                    (hi - lo, Some((lo + hi) / 2.0), false)
                } else if gap >= 1.0 {
                    // Drawn across the middle of where the two frames overlap.
                    let (lo, hi) = (ca.max(cb), (ca + cal).min(cb + cbl));
                    (gap, (hi > lo).then_some((lo + hi) / 2.0), true)
                } else {
                    return unstable();
                };
                // Lengths compare rounded up to a whole point (twelve probes).
                run.push(Tied { priority, relation, length: length.ceil(), line, across, id, second, frame: s });
            }
            let c = of(&v[start]).1;
            let centres = ["centerX", "centerY"].contains(&c.attribute("firstAttribute").unwrap_or("")) && c.attribute("firstAttribute") == c.attribute("secondAttribute");
            for (i, a) in run.iter().enumerate() {
                for b in &run[..i] {
                    let (fa, fb) = (a.frame, b.frame);
                    let same = (fa.x, fa.y, fa.w, fa.h) == (fb.x, fb.y, fb.w, fb.h);
                    let level = (a.priority, a.relation) == (b.priority, b.relation);
                    // Lines of one kind, both placed or both not.
                    // Two deeper views' that aren't placed are neither by id
                    // nor by their frames (four of 160 random documents).
                    let deeper = |id: &str| !siblings.iter().any(|s| s.attribute("id") == Some(id)) && !guides.iter().any(|g| g.0 == id);
                    let unplaced = (centres || a.line.is_none() && b.line.is_none()) && (deeper(a.second) || deeper(b.second));
                    let placed = !centres && !unplaced && a.across == b.across && a.line.is_some() == b.line.is_some();
                    if level && a.length == b.length && !(same || placed || (centres && !unplaced && (fa.x, fa.y) != (fb.x, fb.y))) {
                        return unstable();
                    }
                }
            }
            let mut order: Vec<usize> = (0..run.len()).collect();
            order.sort_by(|&i, &j| {
                let (a, b) = (&run[i], &run[j]);
                let base = a.priority.total_cmp(&b.priority).then(a.relation.cmp(&b.relation)).then(b.length.total_cmp(&a.length));
                match (a.line, b.line) {
                    (Some(la), Some(lb)) => base.then(lb.total_cmp(&la)).then(id_order(a.id).cmp(&id_order(b.id))),
                    _ if centres => base.then(b.frame.y.total_cmp(&a.frame.y)).then(b.frame.x.total_cmp(&a.frame.x)).then(id_order(a.id).cmp(&id_order(b.id))),
                    _ => base.then(id_order(a.id).cmp(&id_order(b.id))),
                }
            });
            let rank: Vec<&str> = order.iter().map(|&i| run[i].id).collect();
            v[start..end].sort_by_key(|t| rank.iter().position(|id| of(t).1.attribute("id") == Some(*id)));
        }
        start = end;
    }
    Ok(())
}

/// A constraint in a tie, as `order_ties` orders it.
struct Tied<'a> {
    priority: f64,
    /// Less than or equal 0, greater than or equal 1, equal 2.
    relation: u8,
    length: f64,
    /// Where its line is, along the other axis: the middle of where a gap's
    /// frames overlap (none where they don't), or of an edge's line.
    line: Option<f64>,
    /// Drawn across a gap rather than along an edge.
    across: bool,
    id: &'a str,
    /// Its second item's id.
    second: &'a str,
    frame: Frame,
}

/// The order of a constraint between a root view and another item, from its
/// attributes and whether the root view is its first item: see
/// `constraint_key`.
fn with_root_key(a1: &str, a2: &str, root_first: bool) -> Result<[usize; 4], String> {
    // Margins and baselines placed by two probes of every attribute.
    const WITH_ROOT: [&str; 19] = [
        "centerXWithinMargins", "centerX", "centerYWithinMargins", "centerY", "rightMargin", "leftMargin", "right", "left", "trailingMargin",
        "leadingMargin", "trailing", "leading", "width", "topMargin", "bottomMargin", "bottom", "top", "firstBaseline", "height",
    ];
    // Leading and trailing edges, each tied with its left or right one.
    const DIRECTIONAL: [(&str, &str); 4] = [("trailingMargin", "rightMargin"), ("leadingMargin", "leftMargin"), ("trailing", "right"), ("leading", "left")];
    let rank = |a: &str| WITH_ROOT.iter().position(|o| *o == a).ok_or_else(|| format!("constraints on {a} are not supported by this ibtool"));
    let (r1, r2) = (rank(a1)?, rank(a2)?);
    let either = |set: &[&str]| set.contains(&a1) || set.contains(&a2);
    let directional = |a: &str| DIRECTIONAL.iter().position(|(d, lr)| *d == a || *lr == a);
    let trailing = |a: &str| directional(a).is_some_and(|i| i % 2 == 0);
    Ok(if either(&["centerXWithinMargins", "centerX"]) {
        [0, r1, r2, 0]
    } else if either(&["centerYWithinMargins", "centerY"]) {
        [1, r1, r2, 0]
    } else if [a1, a2].iter().all(|a| ["rightMargin", "leftMargin", "right", "left"].contains(a)) {
        [2, r1, r2, 0]
    } else if let (Some(d1), Some(d2)) = (directional(a1), directional(a2)) {
        let root_edge = if root_first { a1 } else { a2 };
        // Edges on one side tie whichever way round.
        let side = usize::from(trailing(a1) != trailing(a2) && !trailing(root_edge));
        [3, d1, d2, side]
    } else if a1 == a2
        || [a1, a2].iter().all(|a| ["topMargin", "bottomMargin", "bottom", "top"].contains(a))
        || [a1, a2].iter().all(|a| ["width", "height"].contains(a))
    {
        // A width and a height among them by their ranks (six probes).
        [4, r1, r2, 0]
    } else {
        return fail(format!("constraints between {a1} and {a2} with a root view are not supported by this ibtool"));
    })
}

/// How far a constraint's legacy constant moves for an item's margin
/// attribute (`direction` from `attribute_codes`): the item's own layout
/// margin on that edge when its document gives it margins (leading as left
/// and trailing as right), otherwise 8. A centre within margins moves by
/// half their difference, rounded, a half away from zero (58 probes).
fn margin_offset(c: Node, item: Option<&str>, attribute: &str, direction: i64) -> Result<f64, String> {
    // The item: given, or the view holding the constraint.
    let view = match item {
        Some(id) => c.document().descendants().find(|d| d.is_element() && d.attribute("id") == Some(id)),
        None => c.parent().and_then(|cs| cs.parent()),
    };
    // A stack view has none of its own unless given (a corpus xib), nor has
    // a map view, or a navigation bar on iOS; every other kind of view and
    // a cell itself has 8 (260 probes, on tvOS too).
    let tvos = c.document().root_element().attribute("type").is_some_and(|t| t.contains("AppleTV"));
    let none = view.filter(|v| matches!(v.tag_name().name(), "stackView" | "mapView") || (v.has_tag_name("navigationBar") && !tvos)).map(|_| ([0.0; 4], false));
    let Some((m, _)) = view.map(layout_margins).transpose()?.flatten().or(none) else { return Ok(8.0 * direction as f64) };
    Ok(match attribute {
        "topMargin" => m[0],
        "leftMargin" | "leadingMargin" => m[1],
        "bottomMargin" => -m[2],
        "rightMargin" | "trailingMargin" => -m[3],
        "centerXWithinMargins" => ((m[1] - m[3]) / 2.0).round(),
        "centerYWithinMargins" => ((m[0] - m[2]) / 2.0).round(),
        _ => 0.0,
    })
}

/// A constraint of the document's: its attributes (a margin's own code,
/// then for the legacy keys the edge's, its constant moved by the item's
/// margin), relation, multiplier, constant (a symbolic one is `NSSpace`)
/// and priority.
fn document_constraint(nib: &mut Nib, c: Node, first: Value, second: Option<Value>) -> Result<Value, String> {
    let (v1, l1, s1) = attribute_codes(attr(c, "firstAttribute")?)?;
    let mut values = vec![("NSFirstItem", first), ("NSFirstAttributeV2", Value::Int(v1)), ("NSFirstAttribute", Value::Int(l1))];
    match c.attribute("relation") {
        None => {}
        Some("greaterThanOrEqual") => values.push(("NSRelation", Value::Int(1))),
        Some("lessThanOrEqual") => values.push(("NSRelation", Value::Int(-1))),
        Some(other) => return fail(format!("constraint relation {other} is not supported by this ibtool")),
    }
    if let Some(m) = multiplier(c)? {
        values.push(("NSMultiplier", Value::Double(m)));
    }
    let mut margin = -margin_offset(c, c.attribute("firstItem"), attr(c, "firstAttribute")?, s1)?;
    if let Some(second) = second {
        let (v2, l2, s2) = attribute_codes(attr(c, "secondAttribute")?)?;
        values.extend([("NSSecondItem", second), ("NSSecondAttributeV2", Value::Int(v2)), ("NSSecondAttribute", Value::Int(l2))]);
        margin += margin_offset(c, Some(attr(c, "secondItem")?), attr(c, "secondAttribute")?, s2)?;
    }
    let symbolic = c.attribute("symbolic").is_some();
    let constant = if symbolic { 0.0 } else { c.attribute("constant").map(number).transpose()?.unwrap_or(0.0) };
    if constant != 0.0 {
        values.push(("NSConstantV2", Value::Double(constant)));
    }
    if symbolic {
        values.push(("NSSymbolicConstant", nib.string("NSSpace")));
    }
    values.push(("NSShouldBeArchived", Value::Bool(true)));
    if let Some(p) = c.attribute("priority") {
        let p: i64 = p.parse().map_err(|_| format!("constraint priority {p} is not supported by this ibtool"))?;
        if p != 1000 {
            values.push(("NSPriority", Value::Int(p)));
        }
    }
    if let Some(identifier) = c.attribute("identifier") {
        values.push(("NSLayoutIdentifier", nib.string(identifier)));
    }
    if constant + margin != 0.0 {
        values.push(("NSConstant", Value::Double(constant + margin)));
    }
    Ok(Value::New(Object::new("NSLayoutConstraint", values)))
}

/// A layout attribute's code, its edge's code for the legacy keys, and its
/// margin's direction (1 inward from the leading, left or top, -1 from the
/// trailing, right or bottom, 0 without a margin).
fn attribute_codes(name: &str) -> Result<(i64, i64, i64), String> {
    Ok(match name {
        "leftMargin" => (13, 1, 1),
        "rightMargin" => (14, 2, -1),
        "topMargin" => (15, 3, 1),
        "bottomMargin" => (16, 4, -1),
        "leadingMargin" => (17, 5, 1),
        "trailingMargin" => (18, 6, -1),
        "centerXWithinMargins" => (19, 9, 0),
        "centerYWithinMargins" => (20, 10, 0),
        "firstBaseline" => (12, 12, 0),
        "baseline" => (11, 11, 0),
        other => {
            let code = layout_attribute(other)?;
            (code, code, 0)
        }
    })
}

fn constraint(first: Value, first_attr: i64, second: Option<(Value, i64)>, constant: f64, priority: Option<i64>) -> Value {
    let mut values = vec![("NSFirstItem", first), ("NSFirstAttributeV2", Value::Int(first_attr)), ("NSFirstAttribute", Value::Int(first_attr))];
    if let Some((item, a)) = second {
        values.push(("NSSecondItem", item));
        values.push(("NSSecondAttributeV2", Value::Int(a)));
        values.push(("NSSecondAttribute", Value::Int(a)));
    }
    if constant != 0.0 {
        values.push(("NSConstantV2", Value::Double(constant)));
    }
    values.push(("NSShouldBeArchived", Value::Bool(true)));
    if constant != 0.0 {
        values.push(("NSConstant", Value::Double(constant)));
    }
    if let Some(p) = priority {
        values.push(("NSPriority", Value::Int(p)));
    }
    Value::New(Object::new("NSLayoutConstraint", values))
}

/// The root view's safe-area layout guide, as archived where a constraint
/// first uses it: owned by the view, with the system constraints that pin
/// its edges to the view's.
fn safe_area_guide(nib: &mut Nib, root: &str) -> Value {
    named_safe_area_guide(nib, root, "safe area guide")
}

/// A subview's (or stack view's) own safe-area guide: a placeholder among
/// the objects in its view's turn whether or not constraints use it; one in
/// use is archived as the root view's too (two probes), by the view's own
/// constraints alone.
fn subview_guide(scene: &mut Scene, n: Node, guide: Node, name: &str) -> Result<(), String> {
    only_attributes(guide, &[("key", Some("safeArea")), ("id", None)])?;
    let id = attr(guide, "id")?;
    let mut users = n.document().descendants().filter(|d| *d != guide && d.attributes().any(|a| a.value() == id)).peekable();
    if users.peek().is_some() {
        if !users.all(|c| c.has_tag_name("constraint") && c.parent().and_then(|cs| cs.parent()) == Some(n)) {
            return fail("a subview's safe-area guide used beyond its own constraints is not supported by this ibtool");
        }
        scene.safe_areas.push((id.to_string(), name.to_string()));
    }
    scene.unused_guides.push(name.to_string());
    Ok(())
}

/// The safe-area guide of the view `owner`, named `guide`: a subview's is
/// archived as the root view's (two probes).
fn named_safe_area_guide(nib: &mut Nib, owner: &str, guide: &str) -> Value {
    let root = owner;
    let identifier = nib.string("UIViewSafeAreaLayoutGuide");
    let me = || reference(guide.to_string());
    let view = || reference(root.to_string());
    // NSLayoutAttribute: left 1, right 2, top 3, bottom 4.
    let pins = [("top", me(), 3, view()), ("left", me(), 1, view()), ("bottom", view(), 4, me()), ("right", view(), 2, me())];
    let mut system = Vec::new();
    for (edge, first, a, second) in pins {
        let name = nib.string(&format!("UIViewSafeAreaLayoutGuide-{edge}"));
        system.push(Value::New(Object::new("NSLayoutConstraint", vec![
            ("NSFirstItem", first),
            ("NSFirstAttributeV2", Value::Int(a)),
            ("NSFirstAttribute", Value::Int(a)),
            ("NSSecondItem", second),
            ("NSSecondAttributeV2", Value::Int(a)),
            ("NSSecondAttribute", Value::Int(a)),
            ("NSShouldBeArchived", Value::Bool(false)),
            ("NSLayoutIdentifier", name),
        ])));
    }
    let system = nib.array("NSArray", system);
    Value::New(Object::new("UILayoutGuide", vec![
        ("UILayoutGuideOwningView", view()),
        ("UILayoutGuideIdentifier", identifier),
        ("UILayoutGuideOwningViewIsLocked", Value::Bool(true)),
        ("UILayoutGuideShouldBeArchived", Value::Bool(true)),
        ("UILayoutGuideAllowsNegativeDimensions", Value::Bool(true)),
        ("UILayoutGuideSystemConstraints", system),
    ]).named(guide))
}

/// A constraint's multiplier, as Xcode archives it: a float's value (a
/// ratio `a:b` divided), or None for 1.
fn multiplier(c: Node) -> Result<Option<f64>, String> {
    let Some(m) = c.attribute("multiplier") else { return Ok(None) };
    // Interface Builder writes a ratio with either separator.
    let value = match m.split_once([':', '/']) {
        Some((a, b)) => number(a)? / number(b)?,
        None => number(m)?,
    };
    Ok(if value == 1.0 { None } else { Some(value as f32 as f64) })
}


/// A view controller's legacy top or bottom layout guide: a hidden view with
/// a width constraint UIKit replaces, and the constraints that pin it.
fn legacy_guide(nib: &mut Nib, root: &str, kind: &'static str) -> (Value, Vec<String>) {
    let name = format!("guide {kind}");
    let mut values = vec![
        ("UIDeepDrawRect", Value::Bool(true)),
        ("UIOpaque", Value::Bool(true)),
        ("UIHidden", Value::Bool(true)),
        ("UIAutoresizeSubviews", Value::Bool(true)),
        ("UIViewDoesNotTranslateAutoresizingMaskIntoConstraints", Value::Bool(true)),
    ];
    let support = match constraint(reference(name.clone()), 7, None, 0.0, Some(999)) {
        Value::New(o) => Value::New(Object { class: "_UILayoutSupportConstraint", ..o }.with_fallback("NSLayoutConstraint")),
        _ => unreachable!(),
    };
    values.push(("UIViewAutolayoutConstraints", nib.array("NSMutableArray", vec![support])));
    values.push(("UIViewSemanticContentAttribute", Value::Int(0)));
    nib.large_content(&mut values);
    let identifier = if kind == "top" { "_UIViewControllerTop" } else { "_UIViewControllerBottom" };
    values.push(("_UILayoutGuideIdentifier", nib.string(identifier)));
    let me = || reference(name.clone());
    let view = || reference(root.to_string());
    let pins = if kind == "top" {
        vec![constraint(me(), 5, Some((view(), 5)), 0.0, None), constraint(me(), 3, Some((view(), 3)), 0.0, None), constraint(me(), 8, None, 0.0, None)]
    } else {
        vec![constraint(me(), 5, Some((view(), 5)), 0.0, None), constraint(me(), 8, None, 0.0, None), constraint(view(), 4, Some((me(), 4)), 0.0, None)]
    };
    let mut names = Vec::new();
    let named: Vec<Value> = pins
        .into_iter()
        .map(|p| match p {
            Value::New(o) => {
                let n = nib.fresh();
                names.push(n.clone());
                Value::New(o.named(n))
            }
            _ => unreachable!(),
        })
        .collect();
    values.push(("_UILayoutGuideConstraintsToRemove", nib.array("NSArray", named)));
    let guide = Object::new("_UILayoutGuide", values).with_fallback("UIView").named(name);
    (Value::New(guide), names)
}

fn proxy(nib: &mut Nib, id: &str, name: &str) -> Value {
    let identifier = nib.string(id);
    Value::New(Object::new("UIProxyObject", vec![("UIProxiedObjectIdentifier", identifier)]).named(name))
}

/// `object`'s references to `from`, and its objects', made to `to`.
fn rename_references(object: &mut Object, from: &str, to: &str) {
    for (_, v) in &mut object.values {
        match v {
            Value::Ref(name) if name == from => *name = to.to_string(),
            Value::New(o) => rename_references(o, from, to),
            _ => {}
        }
    }
}

fn outlet(nib: &mut Nib, label: &str, source: &str, destination: &str) -> Value {
    let label = nib.string(label);
    Value::New(Object::new("UIRuntimeOutletConnection", vec![("UILabel", label), ("UISource", reference(source)), ("UIDestination", reference(destination))]))
}

/// An outlet collection: `destinations` in a mutable array, the class the
/// property is filled with, and whether it adds to an existing collection.
fn outlet_collection(nib: &mut Nib, label: &str, source: &str, destinations: Vec<Value>, class: &str, adds: bool) -> Value {
    let label = nib.string(label);
    let collection = nib.array("NSMutableArray", destinations);
    let class = nib.string(class);
    Value::New(Object::new("UIRuntimeOutletCollectionConnection", vec![
        ("UILabel", label),
        ("UISource", reference(source)),
        ("UIDestination", collection),
        ("runtimeCollectionClassName", class),
        ("addsContentToExistingCollection", Value::Bool(adds)),
    ]))
}

/// A navigation item's bar button items' actions and segues' `perform:`,
/// by selector: actions with one selector the right item's first (`items`
/// in the left-right order), the `perform:`s in their templates' order.
/// Custom views' actions, with their masks, follow them by mask and then
/// selector, whatever their items' sides (nine probes); two with one mask
/// and selector are refused.
/// Its first responder actions (`responder`: selector, item) go to the
/// `responder` proxy, with the others by selector (one corpus storyboard).
fn bar_events(
    nib: &mut Nib, items: &[String], actions: &[(String, String, i64)], performs: &[(String, String)], responder: &[(String, String)], controller: &str,
) -> Result<Vec<Value>, String> {
    let mut events: Vec<(&str, usize, &str, &str)> = Vec::new();
    let mut masked: Vec<_> = actions.iter().filter(|a| a.2 != 0).collect();
    masked.sort_by(|a, b| (a.2, &a.0).cmp(&(b.2, &b.0)));
    if masked.windows(2).any(|w| (w[0].2, &w[0].0) == (w[1].2, &w[1].0)) {
        return fail("bar button items' custom views' actions sharing a selector are not supported by this ibtool");
    }
    for (selector, item, _) in actions.iter().filter(|a| a.2 == 0) {
        let from_right = items.len() - items.iter().position(|i| i == item).unwrap_or(0);
        events.push((selector, from_right, item, controller));
    }
    // A custom view's control performs its segue on its event, touch up
    // inside, as its actions keep their masks.
    let (masked_performs, performs): (Vec<&(String, String)>, Vec<&(String, String)>) = performs.iter().partition(|p| is_view_name(&p.0));
    if !masked_performs.is_empty() && (masked_performs.len() > 1 || !masked.is_empty()) {
        return fail("several bar button items' custom views' segues, or one beside their actions, are not supported by this ibtool");
    }
    events.extend(performs.iter().enumerate().map(|(i, (item, template))| ("perform:", i, item.as_str(), template.as_str())));
    for (selector, item) in responder {
        let from_right = items.len() - items.iter().position(|i| i == item).unwrap_or(0);
        events.push((selector, from_right, item, "responder"));
    }
    events.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
    let mut connections: Vec<Value> = events.into_iter().map(|(selector, _, item, destination)| event_connection(nib, selector, item, destination)).collect();
    for (selector, view, mask) in masked {
        let Value::New(mut o) = event_connection(nib, selector, view, controller) else { unreachable!() };
        o.values.push(("UIEventMask", Value::Int(*mask)));
        connections.push(Value::New(o));
    }
    for (view, template) in masked_performs {
        let Value::New(mut o) = event_connection(nib, "perform:", view, template) else { unreachable!() };
        o.values.push(("UIEventMask", Value::Int(64)));
        connections.push(Value::New(o));
    }
    Ok(connections)
}

/// An action without an event mask: a gesture recognizer's or a bar button
/// item's.
/// Whether Objective-C would make `s` a tagged pointer string: up to 7
/// ASCII characters, 9 of the 6-bit alphabet, or 11 of the 5-bit one.
fn tagged_pointer_string(s: &str) -> bool {
    const SIX: &str = "eilotrm.apdnsIc ufkMShjTRxgC4013bDNvwyUL2O856P-B79AFKEWV_zGJ/HYX";
    let n = s.chars().count();
    s.is_ascii() && (n <= 7 || (n <= 9 && s.chars().all(|c| SIX.contains(c))) || (n <= 11 && s.chars().all(|c| SIX[..32].contains(c))))
}

/// A controller's `modalPresentationStyle` as UIModalPresentationStyle, none
/// for automatic (eight probes on navigation controllers).
fn modal_presentation_style(n: Node) -> Result<Option<i64>, String> {
    Ok(match n.attribute("modalPresentationStyle") {
        None | Some("automatic") => None,
        Some("fullScreen") => Some(0),
        Some("pageSheet") => Some(1),
        Some("formSheet") => Some(2),
        Some("currentContext") => Some(3),
        Some("overFullScreen") => Some(5),
        Some("overCurrentContext") => Some(6),
        Some("popover") => Some(7),
        Some(other) => return fail(format!("modalPresentationStyle=\"{other}\" is not supported by this ibtool")),
    })
}

/// A controller's `modalTransitionStyle` as UIModalTransitionStyle, none for
/// the default.
fn modal_transition_style(n: Node) -> Result<Option<i64>, String> {
    Ok(match n.attribute("modalTransitionStyle") {
        None | Some("coverVertical") => None,
        Some("flipHorizontal") => Some(1),
        Some("crossDissolve") => Some(2),
        Some("partialCurl") => Some(3),
        Some(other) => return fail(format!("modalTransitionStyle=\"{other}\" is not supported by this ibtool")),
    })
}

/// An action's event, as UIControlEvents' mask (13 probes): Xcode writes
/// `menuActionTriggered` with none, so it is refused.
fn control_event(event: &str) -> Result<i64, String> {
    Ok(match event {
        "touchDown" => 1,
        "touchDownRepeat" => 2,
        "touchDragInside" => 4,
        "touchDragOutside" => 8,
        "touchDragEnter" => 16,
        "touchDragExit" => 32,
        "touchUpInside" => 64,
        "touchUpOutside" => 128,
        "touchCancel" => 256,
        "valueChanged" => 4096,
        "primaryActionTriggered" => 8192,
        other => return fail(format!("a control's {other} action is not supported by this ibtool")),
    })
}

/// The placeholder a control's action goes to: the scene's view controller
/// (upstream) or its first responder.
/// Whether `id` is a custom object of `n`'s scene.
fn custom_object(n: Node, id: &str) -> bool {
    n.ancestors()
        .find(|a| a.has_tag_name("scene"))
        .is_some_and(|sc| children(sc, "objects").flat_map(|o| children(o, "customObject")).any(|o| o.attribute("id") == Some(id)))
}

/// A gesture recognizer's segue, if it has one: a template in the
/// controller's nib, which the recognizer performs.
fn gesture_segue<'a, 'i>(r: Node<'a, 'i>) -> Option<Node<'a, 'i>> {
    children(r, "connections").flat_map(|c| children(c, "segue")).next()
}

/// A bar button item's custom view, if it has one.
fn custom_view<'a, 'i>(b: Node<'a, 'i>) -> Option<Node<'a, 'i>> {
    b.children().find(|c| c.is_element() && c.attribute("key") == Some("customView"))
}

/// The id of the first responder placeholder of `n`'s scene.
fn first_responder<'a>(n: Node<'a, '_>) -> Option<&'a str> {
    n.ancestors()
        .find(|a| a.has_tag_name("scene"))
        .and_then(|sc| sc.descendants().find(|d| d.has_tag_name("placeholder") && d.attribute("placeholderIdentifier") == Some("IBFirstResponder")))
        .and_then(|r| r.attribute("id"))
}

/// An action's target: the scene's controller (`upstream`), first
/// responder or controller's view, or none for an action on another scene's
/// object, which Xcode drops without a warning (four probes).
fn action_target(scene: &Scene, a: Node) -> Result<Option<String>, String> {
    let destination = attr(a, "destination")?;
    if destination == scene.vc_id {
        return Ok(Some("upstream".into()));
    }
    let own_scene = a.ancestors().find(|n| n.has_tag_name("scene"));
    let responder = own_scene.and_then(|sc| sc.descendants().find(|d| d.has_tag_name("placeholder") && d.attribute("placeholderIdentifier") == Some("IBFirstResponder")));
    if responder.and_then(|r| r.attribute("id")) == Some(destination) {
        return Ok(Some("responder".into()));
    }
    let target = a.document().descendants().find(|d| d.attribute("id") == Some(destination));
    let root = |t: Node| t.attribute("key") == Some("view") && t.parent().and_then(|p| p.attribute("id")) == Some(scene.vc_id);
    if target.is_some_and(root) {
        return Ok(Some(view_name(destination)));
    }
    let target_scene = target.and_then(|t| t.ancestors().find(|n| n.has_tag_name("scene")));
    if own_scene.is_some() && target_scene.is_some() && target_scene != own_scene {
        return Ok(None);
    }
    fail("actions that target anything but the scene's view controller or first responder are not supported by this ibtool")
}

fn event_connection(nib: &mut Nib, selector: &str, source: &str, destination: &str) -> Value {
    let label = nib.string(selector);
    Value::New(Object::new("UIRuntimeEventConnection", vec![("UILabel", label), ("UISource", reference(source)), ("UIDestination", reference(destination))]))
}

fn root_object(nib: &mut Nib, top: Vec<Value>, objects: Vec<Value>, connections: Vec<Value>) -> Object {
    root_object_with_pairs(nib, top, objects, connections, Vec::new())
}

/// A nib's root object with key-value pairs: values set by key path when
/// the nib loads.
fn root_object_with_pairs(nib: &mut Nib, top: Vec<Value>, objects: Vec<Value>, connections: Vec<Value>, pairs: Vec<Value>) -> Object {
    root_object_full(nib, top, objects, connections, Vec::new(), pairs)
}

/// A nib's root object with accessibility configurations and key-value
/// pairs.
fn root_object_full(nib: &mut Nib, top: Vec<Value>, objects: Vec<Value>, connections: Vec<Value>, accessibility: Vec<Value>, pairs: Vec<Value>) -> Object {
    let top = nib.array("NSArray", top);
    let objects = nib.array("NSArray", objects);
    // No connections are the nib's one empty array.
    let connections = if connections.is_empty() { nib.empty_array() } else { nib.array("NSArray", connections) };
    Object::new("NSObject", vec![
        ("UINibTopLevelObjectsKey", top),
        ("UINibObjectsKey", objects),
        ("UINibConnectionsKey", connections),
        ("UINibVisibleWindowsKey", nib.empty_array()),
        ("UINibAccessibilityConfigurationsKey", if accessibility.is_empty() { nib.empty_array() } else { nib.array("NSArray", accessibility) }),
        ("UINibTraitStorageListsKey", nib.empty_array()),
        ("UINibKeyValuePairsKey", if pairs.is_empty() { nib.empty_array() } else { nib.array("NSArray", pairs) }),
        ("IBUINibLNEVersionKey", Value::Int(1)),
    ])
}

/// What a navigation controller's nib needs of its root view controller,
/// which it embeds.
struct RootController<'a, 'i> {
    vc: Node<'a, 'i>,
    /// Whether it has a nib of its own too (initial or identified).
    loadable: bool,
    view_nib_name: String,
    class_name: String,
    /// UIViewController or UITableViewController.
    original_class: &'static str,
    upstream_used: bool,
    /// The segues its view's controls trigger, as listed with their
    /// placeholders' indices, and its own.
    view_segues: Vec<(usize, Node<'a, 'i>)>,
    own_segues: Vec<Node<'a, 'i>>,
    /// Its scene's gesture recognizers in document order, and their ids in
    /// their placeholders' order.
    recognizers: Vec<Node<'a, 'i>>,
    gesture_order: Vec<String>,
    /// Its outlets to its navigation item's custom views, (property, view).
    item_outlets: Vec<(String, String)>,
    /// Its outlets to its navigation item's bar button items, (property,
    /// id), named where the item is compiled.
    bar_outlets: Vec<(String, String)>,
    /// The module of the target's own classes.
    module: Option<String>,
}

/// The id of a navigation controller's root view controller, its one
/// relationship segue, if it has one.
fn navigation_root<'a>(nav: Node<'a, '_>) -> Result<Option<&'a str>, String> {
    only_children(nav, &["navigationBar", "connections", "toolbarItems", "nil", "tabBarItem", "navigationItem", "toolbar", "extendedEdge"])?;
    for c in children(nav, "toolbarItems") {
        if c.has_children() {
            return fail("navigation controllers with toolbar items are not supported by this ibtool");
        }
    }
    // Simulated metrics are Interface Builder's alone (one probe).
    for c in children(nav, "nil").filter(|c| !c.attribute("key").is_some_and(|k| k.starts_with("simulated"))) {
        if c.attribute("name") != Some("viewControllers") {
            return fail("<nil> inside <navigationController> is not supported by this ibtool");
        }
    }
    let Some(connections) = children(nav, "connections").next() else { return Ok(None) };
    only_children(connections, &["segue"])?;
    let segues: Vec<Node> = children(connections, "segue").collect();
    if segues.len() != 1 {
        return fail("navigation controllers with segues other than their root's are not supported by this ibtool");
    }
    only_attributes(segues[0], &[("destination", None), ("kind", Some("relationship")), ("relationship", Some("rootViewController")), ("id", None)])?;
    relationship(segues[0])?;
    attr(segues[0], "destination").map(Some)
}

/// A relationship between controllers has to say it is one: without its
/// kind Xcode takes it for a segue that shows its destination (20 probes).
fn relationship(segue: Node) -> Result<(), String> {
    if segue.attribute("kind").is_none() {
        return fail("a controller's relationship without its kind is not supported by this ibtool");
    }
    Ok(())
}

/// A navigation controller without a root view controller, in its own
/// nib: the controller holding its bar alone, without items (a corpus
/// storyboard's five, and probes). One with a title, a tab bar item or
/// other settings isn't established.
fn rootless_navigation_controller_nib(settings: Settings, module: Option<&str>, nav: Node, swapped: bool) -> Result<(String, Vec<u8>), String> {
    check_navigation_controller(nav)?;
    if nav.attribute("title").is_some() || !controller_settings(nav, None)?.is_empty() || child(nav, "tabBarItem", "tabBarItem").is_some() {
        return fail("a navigation controller without a root view controller, with a title, a tab bar item or presentation settings, is not supported by this ibtool");
    }
    let nav_id = attr(nav, "id")?;
    let name = nav.attribute("storyboardIdentifier").map_or_else(|| format!("UINavigationController-{nav_id}"), str::to_string);
    let mut nib = Nib::new(settings);
    let owner = proxy(&mut nib, "IBFilesOwner", "owner");
    let responder = proxy(&mut nib, "IBFirstResponder", "responder");
    let storyboard = proxy(&mut nib, "UIStoryboardPlaceholder", "storyboard");
    let mut values = Vec::new();
    if let Some(identifier) = nav.attribute("storyboardIdentifier") {
        values.push(("UIStoryboardIdentifier", nib.string(identifier)));
        if nav.attribute("useStoryboardIdentifierAsRestorationIdentifier").is_some() {
            values.push(("UIRestorationIdentifier", nib.string(identifier)));
        }
    }
    values.push(("UINavigationBar", navigation_bar(&mut nib, nav, "controller bar", None, "controller")?));
    if nav.attribute("navigationBarHidden").is_some() {
        values.push(("UINavigationBarHidden", Value::Bool(true)));
    }
    let controller = if swapped || nav.attribute("customClass").is_some() {
        let class = runtime_class_name(nav, module, "UINavigationController")?;
        values.push(("UIClassName", nib.string(&class)));
        values.push(("UIOriginalClassName", nib.string("UINavigationController")));
        Object::new("UIClassSwapper", values)
    } else {
        Object::new("UINavigationController", values)
    };
    let top = vec![owner, responder, storyboard, Value::New(controller.named("controller"))];
    let objects = vec![reference("owner"), reference("responder"), reference("storyboard"), reference("controller"), reference("controller bar")];
    let connections = vec![outlet(&mut nib, "storyboard", "controller", "storyboard"), outlet(&mut nib, "sceneViewController", "owner", "controller")];
    Ok((name, nib::archive(root_object(&mut nib, top, objects, connections))?))
}

/// A controller a container's nib holds: a navigation controller's root
/// or a tab bar controller's child (`name` its object's name, `parent` its
/// container's), as in its own nib, with a tab bar item before its
/// navigation item, which refers to `bar` in a navigation controller.
struct Embedded {
    value: Value,
    templates: segue::Templates,
    /// The name of the navigation item the document gives it, if any.
    navigation_item: Option<String>,
    /// Its navigation item's bar button items, after the templates, and
    /// their actions (selector, item), after the templates' outlets.
    bar_items: Vec<String>,
    bar_actions: Vec<(String, String, i64)>,
    /// Its gesture recognizers' names, in `gesture_listing`'s order, and their
    /// actions (selector, recognizer, target: the controller, or a segue's
    /// template for `perform:`) by selector.
    gestures: Vec<String>,
    gesture_actions: Vec<(String, String, String)>,
    /// Its outlets to its navigation item's custom views, after its
    /// storyboard outlet.
    item_outlets: Vec<(String, String)>,
    /// Its bar button items' key-value pairs (runtime attributes, a
    /// switch's frame).
    item_pairs: Vec<Value>,
    /// Its gesture recognizers whose delegate it is.
    gesture_delegates: Vec<String>,
}

#[allow(clippy::too_many_arguments)]
fn embedded_controller(
    nib: &mut Nib,
    root: &RootController,
    name: &str,
    parent: &str,
    bar: Option<&str>,
    tab_item: Option<Value>,
    nib_names: &HashMap<String, String>,
) -> Result<Embedded, String> {
    let vc = root.vc;
    // Its title is encoded before its navigation item, which may share the
    // string.
    let title = match vc.attribute("title") {
        Some(title) => Some(nib.text(attr(vc, "id")?, "title", title)),
        None => None,
    };
    let explicit_item = child(vc, "navigationItem", "navigationItem");
    let item_name = format!("{name} navigation item");
    let mut bar_items = Vec::new();
    let mut bar_actions = Vec::new();
    let mut bar_segues = Vec::new();
    let mut item_pairs = Vec::new();
    let mut bar_item_outlets: Vec<(String, String)> = Vec::new();
    let item = match (explicit_item, bar) {
        (Some(i), _) => {
            let parts = navigation_item_with(nib, i, &item_name, attr(vc, "id")?, None)?;
            if !parts.title_parts.is_empty() {
                return fail("an embedded controller's title view with subviews or constraints is not supported by this ibtool");
            }
            for (property, id) in &root.bar_outlets {
                let name = parts.item_ids.iter().find(|i| i.0 == *id).map(|i| i.1.clone()).ok_or("an outlet to a bar button item this ibtool doesn't compile is not supported")?;
                bar_item_outlets.push((property.clone(), name));
            }
            item_pairs = parts.pairs;
            bar_items = parts.bar_items;
            bar_actions = parts.actions;
            bar_segues = parts.segues;
            match parts.value {
                Value::New(mut o) => {
                    if let Some(bar) = bar {
                        o.values.push(("UINavigationBar", reference(bar)));
                    }
                    Some(Value::New(o))
                }
                _ => unreachable!(),
            }
        }
        (None, Some(bar)) => Some(Value::New(
            Object::new("UINavigationItem", vec![("UILargeTitleDisplayMode", Value::Int(0)), ("UINavigationBar", reference(bar))])
                .named(format!("{name} implied navigation item")),
        )),
        (None, None) => None,
    };
    let gesture_count = root.recognizers.len();
    // A recognizer's segue, templated as a bar button item's is (one corpus
    // storyboard); beside other segues, refused.
    let gesture_segues: Vec<(Node, String)> =
        root.recognizers.iter().filter_map(|r| gesture_segue(*r).map(|sg| (sg, format!("{name} gesture {}", r.attribute("id").unwrap_or_default())))).collect();
    let only_gesture_segues = root.view_segues.is_empty() && root.own_segues.is_empty() && bar_segues.is_empty();
    if !gesture_segues.is_empty() && (gesture_segues.len() > 1 || !only_gesture_segues) {
        return fail("an embedded controller's gesture recognizer's segue beside other segues is not supported by this ibtool");
    }
    bar_segues.extend(gesture_segues);
    let mut templates = segue::templates(nib, root.module.as_deref(), name, root.upstream_used, 1 + gesture_count, &root.view_segues, &root.own_segues, &bar_segues, nib_names)?;
    let gesture_performs: Vec<(String, String)> = templates.performs.iter().filter(|p| p.0.starts_with(&format!("{name} gesture "))).cloned().collect();
    templates.performs.retain(|p| !p.0.starts_with(&format!("{name} gesture ")));
    let place = SettingsPlace { embedded: true, deeper: parent != "controller", segues: templates.array.is_some(), recognizers: gesture_count > 0, roots: false };
    check_settings_place(vc, nib.platform, place)?;
    // Its gesture recognizers, defined in its external objects table, in
    // their placeholders' order (two probes).
    let mut gestures = Vec::new();
    let mut gesture_actions = Vec::new();
    let mut gesture_delegates = Vec::new();
    if gesture_count > 0 {
        if (templates.array.is_some() && !only_gesture_segues) || !bar_items.is_empty() {
            return fail("an embedded controller's gesture recognizers beside segues or bar button items are not supported by this ibtool");
        }
        let mut defined = Vec::new();
        for r in &root.recognizers {
            let id = attr(*r, "id")?;
            // Its delegate, the controller, as a plain controller's (a
            // corpus storyboard); several aren't established.
            if gesture_delegate(*r) {
                let outlets: Vec<Node> = children(*r, "connections").flat_map(|c| children(c, "outlet")).collect();
                if outlets.len() != 1 || outlets[0].attribute("property") != Some("delegate") || outlets[0].attribute("destination") != vc.attribute("id") || !gesture_delegates.is_empty() {
                    return fail("an embedded controller's gesture recognizer's outlets other than one's delegate are not supported by this ibtool");
                }
                gesture_delegates.push(format!("{name} gesture {id}"));
            }
            if r.attribute("customClass").is_some() {
                return fail("an embedded controller's gesture recognizer with a custom class is not supported by this ibtool");
            }
            let (object, selectors) = gesture_recognizer(nib, None, *r, attr(vc, "id")?)?;
            defined.push((id, format!("{name} gesture {id}"), object, selectors));
        }
        let mut entries = Vec::new();
        for (i, g) in root.gesture_order.iter().enumerate() {
            let k = defined.iter().position(|d| d.0 == g).expect("recognized above");
            let (_, gesture_name, object, _) = &mut defined[k];
            entries.push((i + 1, Value::New(std::mem::replace(object, Object::new("", Vec::new())).named(gesture_name.clone()))));
        }
        templates.external.splice(0..0, entries);
        for (_, gesture_name, _, selectors) in &defined {
            gesture_actions.extend(selectors.iter().map(|s| (s.clone(), gesture_name.clone(), name.to_string())));
        }
        gesture_actions.extend(gesture_performs.iter().map(|(g, t)| ("perform:".to_string(), g.clone(), t.clone())));
        gesture_actions.sort_by(|a, b| a.0.cmp(&b.0));
        gestures = gesture_listing(&root.recognizers)?.into_iter().map(|i| defined[i].1.clone()).collect();
    }
    // An empty table is one object however many controllers have one.
    let external = if templates.external.is_empty() {
        nib.shared("empty dictionary".into(), || Object::new("NSDictionary", vec![("NSInlinedValue", Value::Bool(true))]))
    } else {
        let entries = segue::external_table(nib, std::mem::take(&mut templates.external));
        nib.array("NSDictionary", entries)
    };
    let nib_name = nib.string(&root.view_nib_name);
    let mut values = Vec::new();
    if let Some(title) = title {
        values.push(("UITitle", title));
    }
    if let Some(tab_item) = tab_item {
        values.push(("UITabBarItem", tab_item));
    }
    if let Some(item) = item {
        values.push(("UINavigationItem", item));
    }
    values.extend([("UIExternalObjectsTableForViewLoading", external), ("UINibName", nib_name)]);
    values.extend(controller_identifiers(nib, vc)?);
    values.push(("UIParentViewController", reference(parent)));
    // Not resizing its archived view, after its parent, before the
    // recognizers kept alive (two corpus storyboards).
    if vc.attribute("autoresizesArchivedViewToFullSize").is_some() {
        values.push(("UIAutoresizesArchivedViewToFullSize", Value::Bool(false)));
    }
    // The segue templates before the recognizers kept alive (two probes).
    if let Some(array) = templates.array.take() {
        values.push(("UIStoryboardSegueTemplates", array));
    }
    if gesture_count > 0 {
        let alive = root.recognizers.iter().map(|r| attr(*r, "id").map(|id| reference(format!("{name} gesture {id}")))).collect::<Result<_, _>>()?;
        values.push(("UITopLevelObjectsToKeepAliveFromStoryboard", nib.array("NSArray", alive)));
    }
    values.extend(controller_settings(vc, popover_size(vc)?)?);
    if vc.attribute("clearsSelectionOnViewWillAppear").is_some() {
        values.push(("UIClearsSelectionOnViewWillAppear", Value::Bool(false)));
    }
    // One with its own nib too is swapped in, as it is there.
    let controller = if vc.attribute("customClass").is_some() || root.loadable {
        values.push(("UIClassName", nib.string(&root.class_name)));
        values.push(("UIOriginalClassName", nib.string(root.original_class)));
        Object::new("UIClassSwapper", values)
    } else {
        Object::new(root.original_class, values)
    };
    Ok(Embedded {
        item_pairs,
        gesture_delegates,
        value: Value::New(controller.named(name)),
        templates,
        navigation_item: explicit_item.map(|_| item_name),
        bar_items,
        bar_actions,
        gestures,
        gesture_actions,
        item_outlets: {
            let mut all = root.item_outlets.clone();
            all.extend(bar_item_outlets);
            all.sort();
            all
        },
    })
}

/// A navigation controller's bar (`name`), at the height Xcode gives it
/// whatever the document says, holding `item`.
fn navigation_bar(nib: &mut Nib, nav: Node, name: &str, item: Option<&str>, delegate: &str) -> Result<Value, String> {
    let bar = children(nav, "navigationBar").next().ok_or("a navigation controller without a navigation bar")?;
    only_attributes(
        bar,
        &[
            ("key", Some("navigationBar")), ("contentMode", Some("scaleToFill")), ("insetsLayoutMarginsFromSafeArea", Some("NO")), ("largeTitles", Some("YES")),
            ("preservesSuperviewLayoutMargins", Some("YES")),
            ("barStyle", Some("black")), ("translucent", Some("NO")), ("id", None), ("clipsSubviews", Some("YES")), ("multipleTouchEnabled", Some("YES")),
            ("opaque", Some("NO")),
        ],
    )?;
    // A translucent bar's `opaque="NO"` changes nothing (one corpus
    // storyboard); beside `translucent="NO"` it isn't established.
    if bar.attribute("opaque").is_some() && bar.attribute("translucent").is_some() {
        return fail("a non-opaque navigation bar that isn't translucent is not supported by this ibtool");
    }
    only_children(bar, &["rect", "autoresizingMask", "color", "textAttributes"])?;
    if let Some(c) = children(bar, "color").find(|c| !matches!(c.attribute("key"), Some("backgroundColor" | "tintColor" | "barTintColor"))) {
        return fail(format!("a navigation bar's {} colour is not supported by this ibtool", c.attribute("key").unwrap_or("unkeyed")));
    }
    if let Some(t) = children(bar, "textAttributes").find(|t| !matches!(t.attribute("key"), Some("titleTextAttributes" | "largeTitleTextAttributes"))) {
        return fail(format!("a navigation bar's {} are not supported by this ibtool", t.attribute("key").unwrap_or("unkeyed text attributes")));
    }
    for m in children(bar, "autoresizingMask") {
        if autoresizing_mask(m)? != 0 || m.has_children() {
            return fail("navigation bars with an autoresizing mask are not supported by this ibtool");
        }
    }
    // Without a frame it is at the origin (one probe).
    let f = if frame_node(bar).is_some() { frame(bar)? } else { Frame { x: 0.0, y: 0.0, w: 0.0, h: 0.0 } };
    if f.x != 0.0 {
        return fail("navigation bars not at x 0 are not supported by this ibtool");
    }
    let opaque = bar.attribute("translucent").is_some();
    let mut values = vec![("UIBounds", doubles(&[0.0, 0.0, 0.0, 54.0])), ("UICenter", doubles(&[f.x, f.y + 27.0]))];
    if let Some(c) = child(bar, "color", "backgroundColor") {
        values.push(("UIBackgroundColor", color(nib, c)?));
    }
    values.push(("UIDeepDrawRect", Value::Bool(true)));
    if opaque {
        values.push(("UIOpaque", Value::Bool(true)));
    }
    // Multiple touch before the autoresizing keys, clipping after them
    // (Xcode's master-detail template, two bars); beside opacity or a tint
    // their order isn't established.
    let (touch, clips) = (bar.attribute("multipleTouchEnabled").is_some(), bar.attribute("clipsSubviews").is_some());
    if touch {
        values.push(("UIMultipleTouchEnabled", Value::Bool(true)));
    }
    values.push(("UIAutoresizeSubviews", Value::Bool(true)));
    values.push(("UIAutoresizingMask", Value::Int(2)));
    let tint = match child(bar, "color", "tintColor") {
        Some(own) => Some(own),
        None => document_tint(bar)?,
    };
    if (touch || clips) && (opaque || tint.is_some()) {
        return fail("a navigation bar's multiple touch or clipping beside opacity or a tint is not supported by this ibtool");
    }
    if clips {
        values.push(("UIClipsToBounds", Value::Bool(true)));
    }
    if let Some(tint) = tint {
        values.push(("UITintColor", color(nib, tint)?));
    }
    let hugging = nib.string("{250, 250}");
    values.push(("UIViewContentHuggingPriority", hugging));
    // No layout margins on tvOS (two probes and a corpus storyboard).
    margins_or(&mut values, bar, (nib.platform != Platform::Tvos).then_some(([0.0; 4], true)))?;
    values.push(("UIViewSemanticContentAttribute", Value::Int(0)));
    nib.large_content(&mut values);
    if bar.attribute("barStyle").is_some() {
        values.push(("UIBarStyle", Value::Int(1)));
    }
    if bar.attribute("largeTitles").is_some() {
        values.push(("UIBarPrefersLargeTitles", Value::Bool(true)));
    }
    if let Some(t) = child(bar, "textAttributes", "largeTitleTextAttributes") {
        values.push(("UIBarLargeTitleTextAttributes", text_attributes(nib, t)?));
    }
    values.push(("UIIsLocked", Value::Bool(true)));
    if let Some(c) = child(bar, "color", "barTintColor") {
        values.push(("UIBarTintColor", color(nib, c)?));
    }
    // Without a root controller, no items (two probes).
    if let Some(item) = item {
        let items = nib.array("NSMutableArray", vec![reference(item)]);
        values.push(("UIItems", items));
    }
    values.push(("UIDelegate", reference(delegate)));
    if let Some(t) = child(bar, "textAttributes", "titleTextAttributes") {
        values.push(("UITitleTextAttributes", text_attributes(nib, t)?));
    }
    values.push(("UIBarPosition", Value::Int(2)));
    values.push(("UIBarTranslucence", Value::Int(if opaque { 2 } else { 1 })));
    Ok(Value::New(Object::new("UINavigationBar", values).named(name)))
}

/// A text view's attributed text (`usesAttributedText`): its fragments with
/// their fonts and paragraph styles, as Xcode archives it (a corpus
/// storyboard's three fragments). `UIText` is the plain text and
/// `UIAttributedText` an NSAttributedString of it, its strings as a plain
/// text view's are (mutable beyond 512 characters); with one run its
/// `NSAttributes` is that run's dictionary, with several an array of the
/// distinct dictionaries in order of first use, and `NSAttributeInfo` the
/// runs as (UTF-16 length, dictionary index) pairs of 7-bit varints. A
/// dictionary holds `NSFont` and an `NSParagraphStyle` (its alignment in
/// AppKit's numbering, left left out, and no tab stops). Returns the first
/// run's font and its alignment in UIKit's numbering, the view's own.
fn attributed_text_view(nib: &mut Nib, n: Node, values: &mut Vec<(&'static str, Value)>) -> Result<(Value, i64), String> {
    let string_node = child(n, "attributedString", "attributedText").ok_or("a text view's attributed text without its string")?;
    only_attributes(string_node, &[("key", Some("attributedText"))])?;
    only_children(string_node, &["fragment"])?;
    if nib.localizable {
        return fail("a localizable text view's attributed text is not supported by this ibtool");
    }
    let mut text = String::new();
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut styles: Vec<(String, String, &str)> = Vec::new();
    let mut dictionaries = Vec::new();
    let mut first = None;
    for f in children(string_node, "fragment") {
        only_attributes(f, &[("content", None)])?;
        only_children(f, &["string", "attributes"])?;
        let content = match (f.attribute("content"), child(f, "string", "content")) {
            (Some(c), None) => c.to_string(),
            (None, Some(c)) => {
                only_attributes(c, &[("key", Some("content"))])?;
                c.text().unwrap_or("").to_string()
            }
            _ => return fail("a fragment without one content is not supported by this ibtool"),
        };
        let a = children(f, "attributes").next().ok_or("a fragment without attributes is not supported by this ibtool")?;
        only_attributes(a, &[])?;
        only_children(a, &["font", "paragraphStyle"])?;
        let font_node = child(a, "font", "NSFont").ok_or("a fragment without a font is not supported by this ibtool")?;
        only_attributes(font_node, &[("key", None), ("size", None), ("name", None)])?;
        let (name, size) = (attr(font_node, "name")?, attr(font_node, "size")?);
        if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.') {
            return fail(format!("a fragment's font {name} is not supported by this ibtool"));
        }
        let paragraph = child(a, "paragraphStyle", "NSParagraphStyle").ok_or("a fragment without a paragraph style is not supported by this ibtool")?;
        only_attributes(paragraph, &[("key", None), ("alignment", None), ("lineBreakMode", Some("wordWrapping")), ("baseWritingDirection", Some("natural"))])?;
        let alignment = attr(paragraph, "alignment")?;
        let (uikit, appkit) = match alignment {
            "left" => (0, None),
            "center" => (1, Some(2)),
            "right" => (2, Some(1)),
            other => return fail(format!("a fragment's {other} alignment is not supported by this ibtool")),
        };
        let style = (name.to_string(), size.to_string(), alignment);
        let index = match styles.iter().position(|s| *s == style) {
            Some(i) => i,
            None => {
                let font_value = named_font(nib, name, size)?;
                let mut style_values = Vec::new();
                if let Some(a) = appkit {
                    style_values.push(("NSAlignment", Value::Int(a)));
                }
                style_values.push(("NSTabStops", Value::Nil));
                let entries = vec![nib.string("NSFont"), font_value, nib.string("NSParagraphStyle"), Value::New(Object::new("NSParagraphStyle", style_values))];
                dictionaries.push(nib.array("NSDictionary", entries));
                styles.push(style);
                styles.len() - 1
            }
        };
        if first.is_none() {
            first = Some((name.to_string(), size.to_string(), uikit));
        }
        runs.push((content.encode_utf16().count(), index));
        text.push_str(&content);
    }
    let Some((first_name, first_size, first_alignment)) = first else { return fail("an attributed text without fragments is not supported by this ibtool") };
    let (utf16, utf8) = (text.encode_utf16().count(), text.len());
    if (utf16 > 512) != (utf8 > 512) {
        return fail("a text view's non-ASCII text of about 512 characters is not supported by this ibtool");
    }
    let long = utf16 > 512;
    let mutable = |t: &str| Value::New(Object::new("NSMutableString", vec![("NS.bytes", Value::Data(t.as_bytes().to_vec()))]));
    values.push(("UIText", if long { mutable(&text) } else { nib.string(&text) }));
    let string = if long { mutable(&text) } else { nib.string(&text) };
    let mut attributed = vec![("NSString", string)];
    if runs.len() == 1 {
        attributed.push(("NSAttributes", dictionaries.remove(0)));
    } else {
        let mut info = Vec::new();
        for (length, index) in &runs {
            for mut v in [*length, *index] {
                loop {
                    let byte = (v & 0x7f) as u8;
                    v >>= 7;
                    if v == 0 {
                        info.push(byte);
                        break;
                    }
                    info.push(byte | 0x80);
                }
            }
        }
        attributed.push(("NSAttributes", nib.array("NSMutableArray", dictionaries)));
        attributed.push(("NSAttributeInfo", Value::New(Object::new("NSMutableData", vec![("NS.bytes", Value::Data(info))]))));
    }
    values.push(("UIAttributedText", Value::New(Object::new("NSAttributedString", attributed))));
    // The view's font: the first run's, the same object.
    Ok((named_font(nib, &first_name, &first_size)?, first_alignment))
}

/// A `<font key="NSFont" name size>`'s font, as the fontDescription of the
/// same font and size.
fn named_font(nib: &mut Nib, name: &str, size: &str) -> Result<Value, String> {
    let xml = format!(r#"<fontDescription key="fontDescription" name="{name}" pointSize="{size}"/>"#);
    let description = roxmltree::Document::parse(&xml).map_err(|e| e.to_string())?;
    font(nib, Some(description.root_element()), None)
}

/// A bar's `<textAttributes>`: a dictionary of its text colour (`NSColor`)
/// and font (`NSFont`), in that order.
fn text_attributes(nib: &mut Nib, t: Node) -> Result<Value, String> {
    only_attributes(t, &[("key", None)])?;
    only_children(t, &["color", "fontDescription"])?;
    let mut entries = Vec::new();
    if let Some(c) = children(t, "color").next() {
        if c.attribute("key") != Some("textColor") || children(t, "color").count() > 1 {
            return fail("text attributes other than one text colour and a font are not supported by this ibtool");
        }
        // As a colour-matched document has it, even in one that isn't: a
        // calibrated white text colour is `whiteColor` where the bar's own
        // tint of that white is RGB (a corpus storyboard at toolsVersion 6250).
        let matched = std::mem::replace(&mut nib.color_matched, true);
        nib.text_attributes = true;
        let text_color = color(nib, c);
        nib.color_matched = matched;
        nib.text_attributes = false;
        entries.extend([nib.string("NSColor"), text_color?]);
    }
    if let Some(f) = child(t, "fontDescription", "fontDescription") {
        entries.extend([nib.string("NSFont"), font(nib, Some(f), None)?]);
    }
    Ok(nib.array("NSDictionary", entries))
}

/// A button's plain configuration with a title: a `UIButtonConfiguration`
/// of UIKit's defaults (a clear background and stroke, corner radius 17,
/// title padding 1), its title an attributed string, localizable as
/// `<id>.configuration.title`, and an empty subtitle (four probes).
fn button_configuration(nib: &mut Nib, c: Node, id: &str) -> Result<Value, String> {
    only_attributes(c, &[("key", Some("configuration")), ("style", None), ("image", None), ("catalog", Some("system")), ("title", None)])?;
    only_children(c, &["backgroundConfiguration", "color", "imageReference", "preferredSymbolConfiguration"])?;
    // Its background's corner radius and colour, each customized when
    // given, and its base foreground colour (seven probes and a corpus
    // storyboard); a base background colour, which also fills the
    // background uncustomized, is refused.
    if let Some(other) = children(c, "color").find(|k| k.attribute("key") != Some("baseForegroundColor")) {
        return fail(format!("a button configuration's {} is not supported by this ibtool", other.attribute("key").unwrap_or("colour")));
    }
    let background_node = child(c, "backgroundConfiguration", "background");
    if let Some(b) = background_node {
        only_attributes(b, &[("key", Some("background")), ("cornerRadius", None)])?;
        only_children(b, &["color"])?;
        if children(b, "color").any(|k| k.attribute("key") != Some("backgroundColor")) {
            return fail("a button background's colours other than its background colour are not supported by this ibtool");
        }
    }
    let corner_radius = background_node.and_then(|b| b.attribute("cornerRadius")).map(number).transpose()?;
    let background_color = background_node.and_then(|b| child(b, "color", "backgroundColor"));
    // Its style, and the background colour each but plain has: the tint
    // blue (0, 136/255, 1), translucent when tinted, and a translucent grey
    // (four probes).
    let (style, fill) = match attr(c, "style")? {
        "plain" => (0, None),
        "gray" => (1, Some([120.0 / 255.0, 120.0 / 255.0, 128.0 / 255.0, 0.16])),
        "tinted" => (2, Some([0.0, 136.0 / 255.0, 1.0, 0.18])),
        "filled" => (3, Some([0.0, 136.0 / 255.0, 1.0, 1.0])),
        other => return fail(format!("style=\"{other}\" on <buttonConfiguration> is not supported by this ibtool")),
    };
    let clear = match (background_color, fill) {
        // A background colour of its own replaces the style's (two probes).
        (Some(k), _) => color(nib, k)?,
        (None, None) => nib.system_color("clearColor", &SystemColor::Gray([0.0, 0.0]))?,
        (None, Some(c)) => {
            let (components, text) = exact_color_components(&RGB_KEYS, &c);
            let mut keys = vec![("UIColorComponentCount", Value::Int(4))];
            keys.extend(components);
            keys.push(("NSRGB", Value::Data(text)));
            keys.push(("NSColorSpace", Value::Int(2)));
            Value::New(Object::new("UIColor", keys).with_fallback("NSColor"))
        }
    };
    let stroke = nib.system_color("clearColor", &SystemColor::Gray([0.0, 0.0]))?;
    let insets = nib.string("{0, 0, 0, 0}");
    let background = Object::new("UIBackgroundConfiguration", vec![
        ("customView", Value::Nil),
        ("hasCustomized-customView", Value::Bool(false)),
        ("cornerRadius", Value::Double(corner_radius.unwrap_or(17.0))),
        ("hasCustomized-cornerRadius", Value::Bool(corner_radius.is_some())),
        ("maskedCorners", Value::Int(15)),
        ("hasCustomized-maskedCorners", Value::Bool(false)),
        ("backgroundColor", clear),
        ("hasCustomized-backgroundColor", Value::Bool(background_color.is_some())),
        ("backgroundColorTransformerIdentifier", Value::Int(0)),
        ("hasCustomized-backgroundColorTransformerIdentifier", Value::Bool(false)),
        ("visualEffect", Value::Nil),
        ("hasCustomized-visualEffect", Value::Bool(false)),
        ("visualEffectGroupName", Value::Nil),
        ("hasCustomized-visualEffectGroupName", Value::Bool(false)),
        ("visualEffectblurClippingMode", Value::Int(0)),
        ("image", Value::Nil),
        ("hasCustomized-image", Value::Bool(false)),
        ("imageContentMode", Value::Int(0)),
        ("hasCustomized-imageContentMode", Value::Bool(false)),
        ("backgroundInsets", insets),
        ("hasCustomized-backgroundInsets", Value::Bool(false)),
        ("edgesAddingLayoutMarginsToBackgroundInsets", Value::Int(0)),
        ("hasCustomized-edgesAddingLayoutMarginsToBackgroundInsets", Value::Bool(false)),
        ("strokeColor", stroke),
        ("hasCustomized-strokeColor", Value::Bool(true)),
        ("strokeColorTransformerIdentifier", Value::Int(0)),
        ("hasCustomized-strokeColorTransformerIdentifier", Value::Bool(false)),
        ("strokeWidth", Value::Double(1.0)),
        ("hasCustomized-strokeWidth", Value::Bool(true)),
        ("strokeOutset", Value::Double(0.0)),
        ("hasCustomized-strokeOutset", Value::Bool(false)),
        ("strokeLocation", Value::Int(0)),
        ("defaultStyle", Value::Int(0)),
        ("defaultStyle_v2", Value::Int(0)),
    ]);
    // A system symbol as its image (two probes); other images are refused.
    let image = match (c.attribute("image"), c.attribute("catalog")) {
        (None, None) => match children(c, "imageReference").collect::<Vec<_>>()[..] {
            [] => Value::Nil,
            [r] if r.attribute("key") == Some("image") && r.attribute("catalog").is_some() => nib.image_reference(r)?,
            _ => return fail("a button configuration's image reference other than to a system symbol is not supported by this ibtool"),
        },
        (Some(name), Some(_)) if children(c, "imageReference").next().is_none() => nib.system_image(name),
        _ => return fail("a button configuration's image other than a system symbol is not supported by this ibtool"),
    };
    let foreground = match child(c, "color", "baseForegroundColor") {
        Some(k) => color(nib, k)?,
        None => Value::Nil,
    };
    let symbol = match children(c, "preferredSymbolConfiguration").next() {
        Some(s) if s.attribute("key") == Some("preferredSymbolConfigurationForImage") && !matches!(image, Value::Nil) => symbol_configuration(nib, s)?,
        Some(_) => return fail("a button configuration's symbol configuration without an image is not supported by this ibtool"),
        None => Value::Nil,
    };
    // An empty title, or none, has no attributes (42 probes).
    let text = c.attribute("title").unwrap_or("");
    let mut title = vec![("NSString", nib.text(id, "configuration.title", text))];
    if !text.is_empty() {
        title.push(("NSAttributes", nib.shared("empty attributes".into(), || Object::new("NSDictionary", vec![("NSInlinedValue", Value::Bool(true))]))));
    }
    let subtitle = nib.string("");
    Ok(Value::New(Object::new("UIButtonConfiguration", vec![
        ("UIButtonConfigurationButtonStyle", Value::Int(style)),
        ("UIButtonConfigurationBackground", Value::New(background)),
        ("UIButtonConfigurationCornerStyle", Value::Int(0)),
        ("UIButtonConfigurationButtonSize", Value::Int(0)),
        ("UIButtonConfigurationMacIdiomStyle", Value::Int(0)),
        ("UIButtonConfigurationBaseBackgroundColor", Value::Nil),
        ("UIButtonConfigurationBaseForegroundColor", foreground),
        ("UIButtonConfigurationImage", image),
        ("UIButtonConfigurationPreferredSymbolConfigurationForImage", symbol),
        ("UIButtonConfigurationSymbolContentTransition", Value::Nil),
        ("UIButtonConfigurationShowsActivityIndicator", Value::Bool(false)),
        ("UIButtonConfigurationTitle", Value::New(Object::new("NSAttributedString", title))),
        ("UIButtonConfigurationSubtitle", Value::New(Object::new("NSAttributedString", vec![("NSString", subtitle)]))),
        ("UIButtonConfigurationImagePlacement", Value::Int(2)),
        ("UIButtonConfigurationImagePadding", Value::Float(0.0)),
        ("UIButtonConfigurationTitlePadding", Value::Float(1.0)),
        ("UIButtonConfigurationTitleAlignment", Value::Int(0)),
    ])))
}

/// A navigation controller's attributes, checked.
fn check_navigation_controller(nav: Node) -> Result<(), String> {
    let mut allowed = vec![
        ("id", None),
        ("customClass", None),
        ("customModule", None),
        ("customModuleProvider", None),
        ("storyboardIdentifier", None),
        ("useStoryboardIdentifierAsRestorationIdentifier", Some("YES")),
        ("title", None),
        ("toolbarHidden", Some("NO")),
        ("navigationBarHidden", Some("YES")),
        ("sceneMemberID", Some("viewController")),
    ];
    allowed.extend(CONTROLLER_SETTINGS);
    only_attributes(nav, &allowed)?;
    if let Some(identifier) = nav.attribute("storyboardIdentifier") {
        if identifier.is_empty() || identifier.contains('/') || !identifier.is_ascii() {
            return fail(format!("storyboard identifier {identifier:?} is not supported by this ibtool"));
        }
    } else if nav.attribute("useStoryboardIdentifierAsRestorationIdentifier").is_some() {
        return fail("useStoryboardIdentifierAsRestorationIdentifier without a storyboard identifier is not supported by this ibtool");
    }
    Ok(())
}

/// A controller's settings in the archive's one order, whatever its kind and
/// place: its presentation context, transition and presentation styles,
/// hidden bottom bar, preferred size (`size`), edges, opaque bars and scroll view insets. They follow
/// its children, segue templates and objects kept alive, and precede what
/// its own class adds (docs/clean-room/ibtool.md, "Controllers' settings").
fn controller_settings(n: Node, size: Option<Value>) -> Result<Vec<(&'static str, Value)>, String> {
    let set = |name: &str| n.attribute(name).is_some();
    let mut values = Vec::new();
    if set("definesPresentationContext") {
        values.push(("UIDefinesPresentationContext", Value::Bool(true)));
    }
    if set("providesPresentationContextTransitionStyle") {
        values.push(("UIProvidesPresentationContextTransitionStyle", Value::Bool(true)));
    }
    if let Some(transition) = modal_transition_style(n)? {
        values.push(("UIModalTransitionStyle", Value::Int(transition)));
    }
    if let Some(style) = modal_presentation_style(n)? {
        values.push(("UIModalPresentationStyle", Value::Int(style)));
    }
    if set("hidesBottomBarWhenPushed") {
        values.push(("UIHidesBottomBarWhenPushed", Value::Bool(true)));
    }
    if let Some(size) = size {
        values.push(("UIPreferredContentSize", size));
    }
    if let Some(edges) = extended_edges(n)? {
        values.push(("UIKeyEdgesForExtendedLayout", Value::Int(edges)));
    }
    if set("extendedLayoutIncludesOpaqueBars") {
        values.push(("UIKeyExtendedLayoutIncludesOpaqueBars", Value::Int(1)));
    }
    if set("automaticallyAdjustsScrollViewInsets") {
        values.push(("UIKeyAutomaticallyAdjustsScrollViewInsets", Value::Int(0)));
    }
    Ok(values)
}

/// A view, table view or collection view controller's identifiers, after its
/// nib's name: its storyboard identifier, then its restoration identifier,
/// its own or the storyboard's.
fn controller_identifiers(nib: &mut Nib, vc: Node) -> Result<Vec<(&'static str, Value)>, String> {
    let mut values = Vec::new();
    let (identifier, own) = (vc.attribute("storyboardIdentifier"), vc.attribute("restorationIdentifier"));
    let shared = vc.attribute("useStoryboardIdentifierAsRestorationIdentifier").is_some();
    if shared && (identifier.is_none() || own.is_some()) {
        return fail("useStoryboardIdentifierAsRestorationIdentifier without a storyboard identifier, or beside a restoration identifier, is not supported by this ibtool");
    }
    if let Some(identifier) = identifier {
        values.push(("UIStoryboardIdentifier", nib.string(identifier)));
    }
    if let Some(restoration) = if shared { identifier } else { own } {
        values.push(("UIRestorationIdentifier", nib.string(restoration)));
    }
    Ok(values)
}

/// A controller's size in a popover, its last value of its own.
fn popover_size(vc: Node) -> Result<Option<Value>, String> {
    let Some(v) = children(vc, "value").next() else { return Ok(None) };
    only_attributes(v, &[("key", Some("contentSizeForViewInPopover")), ("type", Some("size")), ("width", None), ("height", None)])?;
    if children(vc, "value").count() > 1 {
        return fail("a controller with several values is not supported by this ibtool");
    }
    Ok(Some(doubles(&[number(attr(v, "width")?)?, number(attr(v, "height")?)?])))
}

/// Where a controller is written, and what of its values stands between its
/// identifiers and its settings there.
#[derive(Clone, Copy, Default)]
struct SettingsPlace {
    /// In a container's nib, or one that is itself in a container's: a
    /// split view controller's child, a tab bar controller's navigation
    /// controller's root.
    embedded: bool,
    deeper: bool,
    /// Beside segues, gesture recognizers, or views beside the controller.
    segues: bool,
    recognizers: bool,
    roots: bool,
}

/// Refuses a view, table view or collection view controller's settings
/// where no document compiled by Xcode has shown them
/// (docs/clean-room/ibtool.md, "Controllers' settings"). For iOS that is
/// beside segues with recognizers in a container, beside either in a
/// container's container, and beside views next to a controller that has
/// segues; for tvOS all but the places and settings listed here.
fn check_settings_place(vc: Node, platform: Platform, place: SettingsPlace) -> Result<(), String> {
    let has = |names: &[&str]| names.iter().any(|n| vc.attribute(*n).is_some());
    let context = has(&["definesPresentationContext", "providesPresentationContextTransitionStyle", "extendedLayoutIncludesOpaqueBars", "hidesBottomBarWhenPushed"]);
    let styles = has(&["modalPresentationStyle", "modalTransitionStyle"]);
    let size = children(vc, "value").next().is_some();
    let edges = children(vc, "extendedEdge").next().is_some();
    let insets = edges || has(&["automaticallyAdjustsScrollViewInsets"]);
    let restoration = has(&["restorationIdentifier"]);
    let plain = vc.has_tag_name("viewController");
    let alone = !place.segues && !place.recognizers && !place.roots;
    // Its storyboard identifier or not resizing its view.
    let named = has(&["storyboardIdentifier", "autoresizesArchivedViewToFullSize"]);
    let unmeasured = if platform == Platform::Tvos {
        if alone && !place.embedded {
            // Its own nib: all, but a list's popover size, or its
            // restoration identifier beside a storyboard one.
            !plain && (size || (restoration && has(&["storyboardIdentifier"])))
        } else {
            // Beside segues or recognizers (a plain controller's), or in a
            // navigation or tab bar controller.
            let shown = !place.roots && !place.deeper && if place.embedded { alone } else { plain && !(place.segues && place.recognizers) };
            named && (!alone || has(&["autoresizesArchivedViewToFullSize"])) && (context || edges) || (!plain && !(place.embedded && shown))
                || styles || size || has(&["automaticallyAdjustsScrollViewInsets"])
                || (restoration && !(plain && place.embedded && shown))
                || (context && !shown)
                || (edges && !(plain && shown))
                || (!plain && has(&["providesPresentationContextTransitionStyle"]))
        }
    } else {
        // Beside settings: with segues or recognizers alone a plain
        // controller's in its own nib, a list's alone.
        let named_unmeasured = place.deeper || place.roots || (place.segues && place.recognizers) || (!alone && (place.embedded || !plain))
            || (place.embedded && !plain && has(&["autoresizesArchivedViewToFullSize"]));
        ((context || styles || size || insets || restoration) && ((place.deeper && !alone) || (place.embedded && place.segues && place.recognizers)))
            || ((context || size) && place.roots && (place.segues || place.recognizers))
            || (restoration && place.embedded && (place.deeper || !alone))
            || (named && (context || styles || size || insets || restoration || has(&["autoresizesArchivedViewToFullSize"])) && named_unmeasured)
    };
    if unmeasured {
        return fail("these settings of a controller here (beside segues, gesture recognizers or each other, or in another controller) are not supported by this ibtool");
    }
    Ok(())
}

/// Refuses a tab bar controller's settings where no document compiled by
/// Xcode has shown them, in a navigation controller or beside custom objects
/// (unless `measured`), but those shown before.
fn check_tab_settings(n: Node, measured: bool) -> Result<(), String> {
    let has = |names: &[&str]| names.iter().any(|a| n.attribute(*a).is_some());
    let unmeasured = has(&["hidesBottomBarWhenPushed", "modalTransitionStyle", "extendedLayoutIncludesOpaqueBars", "modalPresentationStyle"]) || children(n, "extendedEdge").next().is_some();
    if unmeasured && !measured {
        return fail("these settings of a tab bar controller here are not supported by this ibtool");
    }
    Ok(())
}

/// The attributes `controller_settings` reads.
const CONTROLLER_SETTINGS: [(&str, Option<&str>); 7] = [
    ("automaticallyAdjustsScrollViewInsets", Some("NO")),
    ("definesPresentationContext", Some("YES")),
    ("extendedLayoutIncludesOpaqueBars", Some("YES")),
    ("hidesBottomBarWhenPushed", Some("YES")),
    ("modalPresentationStyle", None),
    ("modalTransitionStyle", None),
    ("providesPresentationContextTransitionStyle", Some("YES")),
];

/// A navigation controller's object (`name`), with its root (`root`) and
/// bar inside: in its own nib, or a tab bar controller's child there
/// (`tab`: its tab bar item and parent).
#[allow(clippy::too_many_arguments)]
fn navigation_controller(
    nib: &mut Nib,
    module: Option<&str>,
    nav: Node,
    name: &str,
    root: Embedded,
    root_name: &str,
    swapped: bool,
    title: Option<Value>,
    held: Option<(Option<Value>, &str)>,
) -> Result<Value, String> {
    let bar_name = format!("{name} bar");
    let is_held = held.is_some();
    let item = root.navigation_item.clone().unwrap_or_else(|| format!("{root_name} implied navigation item"));
    let mut values = Vec::new();
    // Its own navigation item, empty, is its first value (one probe); one
    // with anything in it, or beside a title, identifier or parent, isn't
    // established.
    if let Some(own) = child(nav, "navigationItem", "navigationItem") {
        only_attributes(own, &[("key", Some("navigationItem")), ("id", None)])?;
        if own.has_children() || title.is_some() || held.is_some() || nav.attribute("storyboardIdentifier").is_some() || child(nav, "tabBarItem", "tabBarItem").is_some() {
            return fail("a navigation controller's own navigation item, other than an empty one in its own nib, is not supported by this ibtool");
        }
        let parts = navigation_item(nib, own, &format!("{name} navigation item"), attr(nav, "id")?)?;
        values.push(("UINavigationItem", parts.value));
    }
    if let Some(title) = title {
        values.push(("UITitle", title));
    }
    let identifiers = |nib: &mut Nib, values: &mut Vec<(&'static str, Value)>| {
        if let Some(identifier) = nav.attribute("storyboardIdentifier") {
            values.push(("UIStoryboardIdentifier", nib.string(identifier)));
            if nav.attribute("useStoryboardIdentifierAsRestorationIdentifier").is_some() {
                values.push(("UIRestorationIdentifier", nib.string(identifier)));
            }
        }
    };
    if let Some((item, parent)) = held {
        if let Some(item) = item {
            values.push(("UITabBarItem", item));
        }
        // A child's identifiers come before its parent, as an embedded
        // controller's (a corpus storyboard's split view child).
        identifiers(nib, &mut values);
        values.push(("UIParentViewController", reference(parent)));
    } else {
        identifiers(nib, &mut values);
    }
    values.push(("UIChildViewControllers", nib.array("NSMutableArray", vec![root.value])));
    // In a tvOS tab bar controller only these three (three probes).
    let only_bar = nav.attributes().all(|a| !CONTROLLER_SETTINGS.iter().any(|s| s.0 == a.name()) || matches!(a.name(), "hidesBottomBarWhenPushed" | "definesPresentationContext" | "extendedLayoutIncludesOpaqueBars"))
        && children(nav, "extendedEdge").next().is_none();
    if nib.platform == Platform::Tvos && is_held && !only_bar {
        return fail("these settings of a tvOS tab bar controller's navigation controller are not supported by this ibtool");
    }
    values.extend(controller_settings(nav, None)?);
    values.push(("UIViewControllers", nib.array("NSMutableArray", vec![reference(root_name)])));
    values.push(("UINavigationBar", navigation_bar(nib, nav, &bar_name, Some(&item), name)?));
    // A hidden bar right after it (a corpus storyboard); beside a toolbar
    // it isn't established.
    if nav.attribute("navigationBarHidden").is_some() {
        if child(nav, "toolbar", "toolbar").is_some() {
            return fail("a navigation controller's hidden bar beside a toolbar is not supported by this ibtool");
        }
        values.push(("UINavigationBarHidden", Value::Bool(true)));
    }
    // Its shown toolbar after its bar (a corpus launch screen); hidden, or
    // beside a parent or its own navigation item, it isn't established.
    match (child(nav, "toolbar", "toolbar"), nav.attribute("toolbarHidden")) {
        (None, None) => {}
        (Some(t), Some(_)) if !is_held && child(nav, "navigationItem", "navigationItem").is_none() => {
            values.push(("UIToolbar", navigation_toolbar(nib, t, &format!("{name} toolbar"))?));
            values.push(("UIToolbarShown", Value::Bool(true)));
        }
        _ => return fail("a navigation controller's toolbar, other than a shown one in its own nib, is not supported by this ibtool"),
    }
    // Swapped in for its class only when initial, identified or of a
    // custom class.
    let controller = if swapped || nav.attribute("customClass").is_some() {
        let class = runtime_class_name(nav, module, "UINavigationController")?;
        values.push(("UIClassName", nib.string(&class)));
        values.push(("UIOriginalClassName", nib.string("UINavigationController")));
        Object::new("UIClassSwapper", values)
    } else {
        Object::new("UINavigationController", values)
    };
    Ok(Value::New(controller.named(name)))
}

/// A navigation controller's toolbar: as a toolbar in a view, without
/// items or layout margins, 54 points high (Xcode's height for it, as for
/// a navigation bar) and its document width at its document place; an
/// empty mask is UIToolbar's own (a corpus launch screen).
fn navigation_toolbar(nib: &mut Nib, t: Node, name: &str) -> Result<Value, String> {
    only_attributes(t, &[
        ("opaque", Some("NO")), ("clearsContextBeforeDrawing", Some("NO")), ("contentMode", Some("scaleToFill")),
        ("insetsLayoutMarginsFromSafeArea", Some("NO")), ("barStyle", Some("black")), ("id", None), ("key", Some("toolbar")),
    ])?;
    only_children(t, &["rect", "autoresizingMask"])?;
    if t.attribute("opaque").is_none() {
        return fail("an opaque navigation controller's toolbar is not supported by this ibtool");
    }
    for m in children(t, "autoresizingMask") {
        if autoresizing_mask(m)? != 0 || m.has_children() {
            return fail("a navigation controller's toolbar with an autoresizing mask is not supported by this ibtool");
        }
    }
    let f = frame(t)?;
    let mut values = vec![("UIBounds", doubles(&[0.0, 0.0, f.w, 54.0])), ("UICenter", doubles(&[f.x + f.w / 2.0, f.y + 27.0]))];
    values.push(("UIDeepDrawRect", Value::Bool(true)));
    values.push(("UIAutoresizeSubviews", Value::Bool(true)));
    values.push(("UIAutoresizingMask", Value::Int(10)));
    if t.attribute("clearsContextBeforeDrawing").is_some() {
        values.push(("UIClearsContextBeforeDrawing", Value::Bool(false)));
    }
    values.push(("UIViewContentHuggingPriority", nib.string("{250, 250}")));
    if t.attribute("insetsLayoutMarginsFromSafeArea").is_some() {
        values.push(("UIViewInsetsLayoutMarginsFromSafeArea", Value::Int(0)));
    }
    values.push(("UIViewSemanticContentAttribute", Value::Int(0)));
    nib.large_content(&mut values);
    if t.attribute("barStyle").is_some() {
        values.push(("UIBarStyle", Value::Int(1)));
    }
    values.push(("UIItems", nib.empty_array()));
    values.push(("UIBarPosition", Value::Int(1)));
    values.push(("UIBarTranslucence", Value::Int(1)));
    Ok(Value::New(Object::new("UIToolbar", values).named(name.to_string())))
}

/// A navigation controller's title, made before what it holds: a string
/// equal to its root's title is archived with its own.
fn navigation_title(nib: &mut Nib, nav: Node) -> Result<Option<Value>, String> {
    Ok(match nav.attribute("title") {
        Some(title) => Some(nib.text(attr(nav, "id")?, "title", title)),
        None => None,
    })
}

/// A navigation controller's nib: the scenes' placeholders, the controller
/// swapped in for UINavigationController, its root view controller (as in
/// its own nib, with its navigation item, real or implied) and its bar.
fn navigation_controller_nib(
    settings: Settings,
    module: Option<&str>,
    nav: Node,
    root: &RootController,
    swapped: bool,
    nib_names: &HashMap<String, String>,
) -> Result<(String, Vec<u8>), String> {
    check_navigation_controller(nav)?;
    // Its tab bar item, in its own nib too, is its first value after its
    // title, before its identifiers, and follows its bar in the objects
    // (four probes).
    let has_tab_item = child(nav, "tabBarItem", "tabBarItem").is_some();
    let nav_id = attr(nav, "id")?;
    let name = nav.attribute("storyboardIdentifier").map_or_else(|| format!("UINavigationController-{nav_id}"), str::to_string);
    let mut nib = Nib::new(settings);
    // The root's scene's storyboard placeholder comes first.
    let root_storyboard = proxy(&mut nib, "UIStoryboardPlaceholder", "root storyboard");
    let owner = proxy(&mut nib, "IBFilesOwner", "owner");
    let responder = proxy(&mut nib, "IBFirstResponder", "responder");
    let storyboard = proxy(&mut nib, "UIStoryboardPlaceholder", "storyboard");
    let title = navigation_title(&mut nib, nav)?;
    let tab_item = if has_tab_item { Some(tab::tab_bar_item(&mut nib, nav, "tab bar item")?.0) } else { None };
    // The root's own tab bar item, before its navigation item, listed after
    // it (a corpus storyboard); beside the navigation controller's own it
    // isn't established.
    let root_tab_item = child(root.vc, "tabBarItem", "tabBarItem").is_some();
    if root_tab_item && has_tab_item {
        return fail("tab bar items on both a navigation controller and its root are not supported by this ibtool");
    }
    let root_tab = if root_tab_item { Some(tab::tab_bar_item(&mut nib, root.vc, "root tab bar item")?.0) } else { None };
    let mut embedded = embedded_controller(&mut nib, root, "root", "controller", Some("controller bar"), root_tab, nib_names)?;
    let mut item_pairs = std::mem::take(&mut embedded.item_pairs);
    let gesture_delegates = std::mem::take(&mut embedded.gesture_delegates);
    let explicit_item = embedded.navigation_item.clone();
    let templates_objects = std::mem::take(&mut embedded.templates.objects);
    let templates_outlets = std::mem::take(&mut embedded.templates.outlets);
    let bar_items = std::mem::take(&mut embedded.bar_items);
    let bar_actions = std::mem::take(&mut embedded.bar_actions);
    let templates_performs = std::mem::take(&mut embedded.templates.performs);
    let gestures = std::mem::take(&mut embedded.gestures);
    let gesture_actions = std::mem::take(&mut embedded.gesture_actions);
    let item_outlets = std::mem::take(&mut embedded.item_outlets);
    let mut controller = navigation_controller(&mut nib, module, nav, "controller", embedded, "root", swapped, title, None)?;
    if let (Some(item), Value::New(o)) = (tab_item, &mut controller) {
        let at = usize::from(o.values.first().is_some_and(|v| v.0 == "UITitle"));
        o.values.insert(at, ("UITabBarItem", item));
    }
    // The root's gesture recognizers follow the controller (two probes).
    let mut objects = vec![reference("root storyboard"), reference("owner"), reference("responder"), reference("storyboard"), reference("controller")];
    objects.extend(gestures.iter().map(|g| reference(g.clone())));
    objects.push(reference("controller bar"));
    if child(nav, "toolbar", "toolbar").is_some() {
        objects.push(reference("controller toolbar"));
    }
    // Its own navigation item after its bar (one probe).
    if child(nav, "navigationItem", "navigationItem").is_some() {
        objects.push(reference("controller navigation item"));
    }
    if has_tab_item {
        objects.push(reference("tab bar item"));
    }
    objects.push(reference("root"));
    if let Some(item) = explicit_item {
        objects.push(reference(item));
    }
    if root_tab_item {
        objects.push(reference("root tab bar item"));
    }
    objects.extend(templates_objects);
    objects.extend(bar_items.iter().map(|b| reference(b.clone())));
    let mut connections = vec![outlet(&mut nib, "storyboard", "controller", "storyboard"), outlet(&mut nib, "storyboard", "root", "root storyboard")];
    for (property, view) in &item_outlets {
        connections.push(outlet(&mut nib, property, "root", view));
    }
    // A recognizer's delegate outlet after the storyboard outlets (a corpus
    // storyboard); beside outlets to custom views not established.
    if !gesture_delegates.is_empty() && !item_outlets.is_empty() {
        return fail("a navigation controller's root's gesture recognizer's delegate beside its outlets is not supported by this ibtool");
    }
    for g in &gesture_delegates {
        connections.push(outlet(&mut nib, "delegate", g, "root"));
    }
    connections.push(outlet(&mut nib, "sceneViewController", "owner", "controller"));
    for t in &templates_outlets {
        connections.push(outlet(&mut nib, "viewController", t, "root"));
    }
    connections.extend(bar_events(&mut nib, &bar_items, &bar_actions, &templates_performs, &[], "root")?);
    for (selector, gesture, target) in &gesture_actions {
        connections.push(event_connection(&mut nib, selector, gesture, target));
    }
    let mut top = vec![root_storyboard, owner, responder, storyboard, controller];
    top.extend(gestures.iter().map(|g| reference(g.clone())));
    // The root's runtime attributes, as key-value pairs on it, or its bar
    // button items' (a corpus storyboard); both together aren't
    // established.
    let mut pairs = runtime_attributes(&mut nib, root.vc, "root")?;
    if !pairs.is_empty() && !item_pairs.is_empty() {
        return fail("runtime attributes of both a navigation controller's root and its bar button items are not supported by this ibtool");
    }
    pairs.append(&mut item_pairs);
    Ok((name, nib::archive(root_object_with_pairs(&mut nib, top, objects, connections, pairs))?))
}

pub fn compile(xml: &str, minimum_deployment_target: Option<&str>, module: Option<&str>, localizable: bool) -> Result<Compiled, String> {
    compile_document(xml, minimum_deployment_target, module, localizable, None)
}

/// A xib rewritten as a one-scene storyboard (xib.rs): its view nib has the
/// nib's own File's Owner where a scene's has its controller's placeholder,
/// and the owner's `view` outlet only when the xib has it (as the
/// controller's outlet).
/// What a xib's rewriting as a storyboard (xib.rs) leaves out of it: where
/// its first responder is among its view and the cells and views beside it
/// (0 before the view), which the nib's objects follow (three probes, two
/// corpus xibs), and which of those had a safe-area guide.
#[derive(Default)]
pub struct XibLayout {
    pub responder_at: usize,
    pub cell_guides: Vec<String>,
    /// Whether its view is the placeholder a lone view is compiled beside,
    /// left out of the nib.
    pub placeholder: bool,
    /// Whether its view is a top-level view controller's, archived inside
    /// a `UIViewController` listed before it.
    pub in_controller: bool,
    /// A xib deploying before iOS 8: the idiom whose nib this is.
    pub idiom: Option<Idiom>,
    /// The ids of its top-level objects with a freeform simulated size
    /// (which the rewrite leaves out), keeping their frames on the generic
    /// canvas.
    pub freeform: Vec<String>,
}

/// A xib rewritten as a one-scene storyboard (xib.rs), the table view
/// cells beside its view in the scene's objects after the controller.
pub fn compile_xib(xml: &str, minimum_deployment_target: Option<&str>, module: Option<&str>, localizable: bool, layout: &XibLayout) -> Result<Compiled, String> {
    compile_document(xml, minimum_deployment_target, module, localizable, Some(layout))
}

/// A main window xib (xib.rs): its window, custom objects and container
/// controller.
pub fn compile_xib_window(xml: &str, minimum_deployment_target: Option<&str>, module: Option<&str>, localizable: bool) -> Result<Vec<u8>, String> {
    window::compile(xml, target_major(minimum_deployment_target)?, module, localizable)
}

/// A xib's top-level table view cell (xib.rs), its canvas location and
/// safe-area guide taken out (`safe_area`: whether it had one): its nib is
/// the one Xcode compiles for a prototype cell, the guide listed.
/// A xib's collection view cell, as a collection view's prototype cell's nib.
pub fn compile_xib_collection_cell(xml: &str, minimum_deployment_target: Option<&str>, module: Option<&str>, localizable: bool, safe_area: Option<&str>) -> Result<Vec<u8>, String> {
    let doc = Document::parse(xml).map_err(|e| e.to_string())?;
    let root = doc.root_element();
    let cell = children(root, "objects").flat_map(|o| children(o, "collectionViewCell")).next().ok_or("a xib without a cell")?;
    check_places(root)?;
    check_symbols(root)?;
    check_written(root, false, xib_platform(root))?;
    let target = target_major(minimum_deployment_target)?;
    let settings = Settings { platform: xib_platform(root), color_matched: root.attribute("colorMatched") == Some("YES"), localizable, target };
    let xib = collection::XibCell { safe_area, before_17: target.map(|t| t < 17) };
    collection::cell_nib(settings, module, cell, false, Some(xib))
}

pub fn compile_xib_cell(xml: &str, minimum_deployment_target: Option<&str>, module: Option<&str>, localizable: bool, safe_area: Option<&str>) -> Result<Vec<u8>, String> {
    let doc = Document::parse(xml).map_err(|e| e.to_string())?;
    let root = doc.root_element();
    let cell = children(root, "objects").flat_map(|o| children(o, "tableViewCell")).next().ok_or("a xib without a cell")?;
    check_places(root)?;
    check_symbols(root)?;
    check_written(root, false, xib_platform(root))?;
    let settings = Settings { platform: xib_platform(root), color_matched: root.attribute("colorMatched") == Some("YES"), localizable, target: target_major(minimum_deployment_target)? };
    table::cell_nib(settings, module, cell, false, Some(safe_area))
}

/// Refuses a document that leaves out what Interface Builder always writes,
/// where Xcode then compiles something else than with it and this ibtool
/// didn't notice: found by taking one thing at a time out of documents
/// compiled correctly (docs/clean-room/ibtool.md, "What Interface Builder
/// always writes").
fn check_written(root: Node, storyboard: bool, platform: Platform) -> Result<(), String> {
    for n in root.descendants().filter(|n| n.is_element()) {
        let tag = n.tag_name().name();
        let without = |names: &[&'static str]| names.iter().copied().find(|a| n.attribute(*a).is_none());
        let no_mask = || children(n, "autoresizingMask").next().is_none();
        let has_plug_in = || children(n, "dependencies").flat_map(|d| children(d, "plugIn")).next().is_some();
        let missing = match tag {
            "label" | "searchBar" => without(&["contentMode"]),
            "textField" => without(&["opaque", "contentHorizontalAlignment"]),
            "switch" | "activityIndicatorView" => without(&["opaque"]),
            "segue" if n.attribute("kind") == Some("relationship") => without(&["relationship"]),
            "viewController" | "tableViewController" | "collectionViewController" | "navigationController" | "tabBarController" | "splitViewController"
            | "pageViewController" | "viewControllerPlaceholder"
                if storyboard =>
            {
                without(&["sceneMemberID"])
            }
            "tableViewCell" if no_mask() => Some("autoresizingMask"),
            "tableViewCell" => without(&["selectionStyle"]),
            "tableViewCellContentView" | "collectionViewCell" | "collectionViewCellContentView" | "refreshControl" if no_mask() => Some("autoresizingMask"),
            "tableView" if no_mask() && n.attribute("translatesAutoresizingMaskIntoConstraints") != Some("NO") => Some("autoresizingMask"),
            "document" if platform == Platform::Tvos && !has_plug_in() => Some("plugIn"),
            _ => None,
        };
        if let Some(what) = missing {
            return fail(format!("<{tag}> without its {what}, which Interface Builder always writes, is not supported by this ibtool"));
        }
        // Xcode archives nothing for it, beside other states too.
        if tag == "state" && n.attributes().all(|a| a.name() == "key") && !n.children().any(|c| c.is_element()) {
            return fail("a button state without anything in it is not supported by this ibtool");
        }
        // Its one symbol configuration, under the one key it has there.
        if matches!(tag, "state" | "imageView") {
            let all = children(n, "preferredSymbolConfiguration").collect::<Vec<_>>();
            if all.len() > 1 || all.iter().any(|c| c.attribute("key") != Some("preferredSymbolConfiguration")) {
                return fail(format!("several symbol configurations in <{tag}>, or one with another key, are not supported by this ibtool"));
            }
        }
        // Xcode archives the content view's guide all the same.
        if tag == "collectionViewCell" && children(n, "viewLayoutGuide").next().is_some() && !children(n, "constraints").any(|c| c.has_children()) {
            if children(n, "view").any(|v| v.attribute("key") == Some("contentView") && children(v, "subviews").any(|s| s.children().any(|c| c.is_element()))) {
                return fail("an old-format collection view cell with a safe-area guide and subviews but no constraints of its own is not supported by this ibtool");
            }
        }
    }
    Ok(())
}

/// What tvOS documents Xcode compiled as this ibtool does hold: a line for an
/// element in a place (`tvos_place`), then its attributes, with their values
/// unless they are free (`TVOS_FREE`, or a number), and its children (`<name`
/// or `<name.key`), a constraint to its margins (`margin`, `margin=own` if it
/// has its own) and its layout guides in use (`guide=key`).
const TVOS_SHOWN: &str = include_str!("storyboard/tvos_shown.txt");

/// Attributes of any value: names, texts, ids and classes.
const TVOS_FREE: &[&str] = &[
    "title", "text", "name", "destination", "property", "selector", "target", "placeholder", "image", "firstItem", "secondItem", "customClass", "customModule",
    "storyboardIdentifier", "identifier", "reuseIdentifier", "restorationIdentifier", "content", "systemColor", "tableViewCell", "headerTitle", "footerTitle",
    "storyboardName", "bundleIdentifier", "referencedIdentifier",
];

/// Where an element of a tvOS document is: in, or as, which kind of cell and
/// where that is, a controller's own view (`root`) or anywhere else (`-`).
fn tvos_place(n: Node) -> String {
    const CELLS: [&str; 3] = ["tableViewCell", "collectionViewCell", "collectionReusableView"];
    match n.ancestors().find(|a| CELLS.contains(&a.tag_name().name())) {
        Some(cell) => {
            let place = match cell.parent() {
                Some(p) if p.has_tag_name("objects") || p.has_tag_name("prototypes") || p.has_tag_name("cells") => cell_place(cell),
                _ => "storyboard",
            };
            format!("{}.{place}", cell.tag_name().name())
        }
        None if n.attribute("key") == Some("view") => "root".into(),
        None => "-".into(),
    }
}

/// Refuses a tvOS document with anything no tvOS document compiled by Xcode
/// has shown in its place: an element, an attribute or its value, a child, a
/// constraint to margins or a layout guide in use (`TVOS_SHOWN`), and a few
/// combinations of those.
pub fn check_tvos(root: Node) -> Result<(), String> {
    let shown: HashMap<(&str, &str), HashSet<&str>> = TVOS_SHOWN
        .lines()
        .filter_map(|l| {
            let mut words = l.split(' ').filter(|w| !w.is_empty());
            Some(((words.next()?, words.next()?), words.collect()))
        })
        .collect();
    let refused = |n: Node, what: &str| fail(format!("{what} on <{}> for tvOS is not supported by this ibtool", n.tag_name().name()));
    let seen = |n: Node, what: &str| shown.get(&(n.tag_name().name(), tvos_place(n).as_str())).is_some_and(|items| items.contains(what));
    let find = |id: &str| root.descendants().find(|d| d.is_element() && d.attribute("id") == Some(id));
    // Not looked into: what isn't compiled, sizes and positions.
    const APART: [&str; 7] = ["dependencies", "resources", "rect", "point", "size", "inferredMetricsTieBreakers", "device"];
    for n in root.descendants().filter(|n| n.is_element()) {
        if n.ancestors().any(|a| APART.contains(&a.tag_name().name())) || matches!(n.tag_name().name(), "document" | "scenes") {
            continue;
        }
        let tag = n.tag_name().name();
        let place = tvos_place(n);
        let Some(items) = shown.get(&(tag, place.as_str())) else {
            return fail(format!("<{tag}> here for tvOS is not supported by this ibtool"));
        };
        for a in n.attributes() {
            let (name, value) = (a.name(), a.value());
            if matches!(name, "id" | "key" | "userLabel" | "sceneMemberID" | "sceneID" | "ambiguous" | "misplaced") {
                continue;
            }
            if tag == "constraint" && matches!(name, "firstAttribute" | "secondAttribute") && value.contains("argin") {
                let to = match n.attribute(if name == "firstAttribute" { "firstItem" } else { "secondItem" }) {
                    Some(id) => find(id),
                    None => n.parent().and_then(|p| p.parent()),
                };
                let Some(view) = to else { continue };
                let own = children(view, "edgeInsets").next().is_some() || children(view, "directionalEdgeInsets").next().is_some();
                if !seen(view, if own { "margin=own" } else { "margin" }) {
                    return refused(view, "a constraint to the margins");
                }
                // Centres within uneven margins: a plain or stack view's.
                let uneven = layout_margins(view).ok().flatten().is_some_and(|m| m.0[0] != m.0[2] || m.0[1] != m.0[3]);
                if uneven && value.ends_with("WithinMargins") && !matches!(view.tag_name().name(), "view" | "stackView") {
                    return refused(view, "a centre within uneven margins");
                }
                continue;
            }
            let free = TVOS_FREE.contains(&name) || (!value.is_empty() && value.bytes().all(|b| b.is_ascii_digit() || b"-+.:eE".contains(&b)));
            let item = if free { name.to_string() } else { format!("{name}={value}") };
            if !items.contains(item.as_str()) {
                return refused(n, &item);
            }
        }
        for c in n.children().filter(|c| c.is_element() && !APART.contains(&c.tag_name().name())) {
            let item = c.attribute("key").map_or_else(|| format!("<{}", c.tag_name().name()), |k| format!("<{}.{k}", c.tag_name().name()));
            if !items.contains(item.as_str()) {
                return refused(n, &format!("{item}>"));
            }
        }
        if tag == "viewLayoutGuide" {
            let id = n.attribute("id");
            let used = root.descendants().any(|c| c.has_tag_name("constraint") && id.is_some() && [c.attribute("firstItem"), c.attribute("secondItem")].contains(&id));
            if let Some(owner) = n.parent().filter(|_| used) {
                if !seen(owner, &format!("guide={}", n.attribute("key").unwrap_or_default())) {
                    return refused(owner, "a layout guide in use");
                }
            }
        }
        // Each shown, but not together.
        let has = |what: &str| n.attribute(what).is_some();
        let together = match tag {
            "stackView" => has("layoutMarginsFollowReadableWidth") && has("preservesSuperviewLayoutMargins"),
            "preferredSymbolConfiguration" => has("configurationType") && has("scale"),
            "imageView" => children(n, "preferredSymbolConfiguration").next().is_some() && !has("image"),
            _ => false,
        };
        if together {
            return refused(n, "this combination");
        }
    }
    Ok(())
}

/// What of a table view cell and its content view Xcode has shown in some
/// places alone (`cell_place`): the element, the attribute or child
/// (`name=value,value` for an attribute any value of which but those is meant)
/// and the places. For tvOS `TVOS_SHOWN` says it.
const CELL_PLACES: &[(&str, &str, &[&str])] = &[
    ("tableViewCell", "constraints", &["xib", "prototype"]),
    ("tableViewCell", "opaque", &["xib", "prototype"]),
    ("tableViewCell", "userInteractionEnabled", &["xib", "prototype"]),
    ("tableViewCell", "indentationLevel", &["xib", "prototype"]),
    ("tableViewCell", "accessoryType", &["xib", "prototype", "static"]),
    ("tableViewCell", "accessoryType=disclosureIndicator", &["xib", "prototype"]),
    ("tableViewCell", "selectionStyle=default", &["xib", "prototype", "static"]),
    ("tableViewCell", "selectionStyle=default,none", &["xib", "prototype"]),
];

/// How a scroll view scrolls, but for which way it bounces.
const HOW_IT_SCROLLS: &[&str] = &["bounces", "scrollEnabled", "delaysContentTouches", "canCancelContentTouches", "keyboardDismissMode", "indicatorStyle", "contentInsetAdjustmentBehavior"];

/// Where a table view cell is: a xib's own (`xib`), beside a xib's other
/// top-level objects (`beside`), a table's prototype or a static table's.
fn cell_place(cell: Node) -> &'static str {
    match cell.parent() {
        Some(p) if p.has_tag_name("objects") => {
            let top = p.children().filter(|c| c.is_element() && !c.has_tag_name("placeholder") && !c.has_tag_name("customObject")).count();
            if top > 1 { "beside" } else { "xib" }
        }
        Some(p) if p.has_tag_name("prototypes") => "prototype",
        _ => "static",
    }
}

/// Whether a node has an attribute (of another value than those given as
/// `name=value,value`) or a child of that name.
fn has_part(n: Node, what: &str) -> bool {
    match what.split_once('=') {
        Some((name, values)) => n.attribute(name).is_some_and(|v| values.split(',').all(|x| x != v)),
        None => n.attribute(what).is_some() || children(n, what).next().is_some(),
    }
}

/// Whether Xcode has shown an image reference like this one in such a
/// holder: to a system symbol with any scale, value and rendering mode this
/// ibtool compiles (57 probes).
fn reference_shown(reference: Node) -> bool {
    let bare = !reference.attributes().any(|a| matches!(a.name(), "symbolScale" | "variableValue" | "renderingMode")) && children(reference, "hierarchicalColors").next().is_none();
    match reference.parent().map_or("", |p| p.tag_name().name()) {
        // One naming only its image is the image view's own `image`.
        "imageView" if bare => reference.attribute("catalog").is_none(),
        "imageView" | "state" | "buttonConfiguration" => !bare,
        _ => true,
    }
}

/// Whether each constraint is held where Interface Builder puts it, by the
/// nearest view both its items are in: Xcode moves one that isn't to that view
/// (12 documents of our own), which this ibtool doesn't.
fn check_holders(document: Node) -> Result<(), String> {
    let view_of = |id: &str| {
        let item = document.descendants().find(|d| d.is_element() && d.attribute("id") == Some(id))?;
        match item.tag_name().name() {
            "viewLayoutGuide" => item.parent(),
            "viewControllerLayoutGuide" => None,
            _ => Some(item),
        }
    };
    for held in document.descendants().filter(|d| d.has_tag_name("constraints")) {
        let Some(holder) = held.parent() else { continue };
        for c in children(held, "constraint") {
            let (Some(first), Some(second)) = (c.attribute("firstItem").map_or(Some(holder), view_of), c.attribute("secondItem").and_then(view_of)) else { continue };
            if first == holder || second == holder || first == second {
                continue;
            }
            let nearest = first.ancestors().filter(|a| !a.has_tag_name("subviews")).find(|a| second.ancestors().any(|b| b == *a));
            // A table cell's own stay with it (docs, a table cell's own constraints).
            let in_cell = holder.has_tag_name("tableViewCell") && nearest.is_some_and(|n| n.has_tag_name("tableViewCellContentView") && n.parent() == Some(holder));
            if nearest != Some(holder) && !in_cell {
                return fail(format!("the constraint {}, held by another view than the nearest one its items are in, is not supported by this ibtool", c.attribute("id").unwrap_or("")));
            }
        }
    }
    Ok(())
}

/// Whether each system symbol an element names is among the document's
/// resources as one, as Interface Builder always lists it: of one that isn't,
/// Xcode finds the symbol in some runs and not in others (48 documents, each
/// compiled 8 times with it listed and 8 times without: none of 384 runs
/// gave another output, and 27 of 384).
fn check_symbols(document: Node) -> Result<(), String> {
    let images = children(document, "resources").flat_map(|r| children(r, "image"));
    let listed: Vec<&str> = images.filter(|i| i.attribute("catalog") == Some("system")).filter_map(|i| i.attribute("name")).collect();
    for n in document.descendants().filter(|n| n.attribute("catalog") == Some("system") && !n.has_tag_name("image")) {
        if n.attribute("image").is_some_and(|i| !listed.contains(&i)) {
            return fail("a system symbol that isn't among the document's resources is not supported by this ibtool");
        }
    }
    Ok(())
}

/// Refuses what Xcode has shown, but not in this place (`CELL_PLACES`, how
/// a controller's own view scrolls, and images with settings).
fn check_places(root: Node) -> Result<(), String> {
    for n in root.descendants().filter(|n| n.is_element()) {
        let tag = n.tag_name().name();
        let own = n.attribute("key") == Some("view");
        let outer = n.parent().is_some_and(|p| p.has_tag_name("objects"));
        let what = match tag {
            // Top-level in a xib, or beside a controller.
            "scrollView" if outer && n.attribute("alwaysBounceVertical").is_some() && n.attribute("alwaysBounceHorizontal").is_some() => Some("alwaysBounceHorizontal"),
            "scrollView" if outer => HOW_IT_SCROLLS.iter().copied().find(|a| n.attribute(*a).is_some()),
            "tableView" if outer && n.attribute("keyboardDismissMode").is_some_and(|m| m.ends_with("WithAccessory")) => Some("keyboardDismissMode"),
            "tableView" if outer || (own && !n.parent().is_some_and(|p| p.has_tag_name("tableViewController"))) => ["scrollEnabled", "delaysContentTouches", "canCancelContentTouches", "indicatorStyle", "contentInsetAdjustmentBehavior"].into_iter().find(|a| n.attribute(*a).is_some()),
            // A controller's navigation item's, of a title or a system item
            // (six probes).
            "barButtonItem" if n.attribute("enabled").is_some() => {
                let item = n.parent().filter(|p| p.has_tag_name("navigationItem") && p.attribute("key") == Some("navigationItem"));
                let shown = matches!(n.attribute("key"), Some("leftBarButtonItem" | "rightBarButtonItem" | "backBarButtonItem"))
                    && (n.attribute("title").is_some() || n.attribute("systemItem").is_some())
                    && n.attribute("image").is_none()
                    && !n.children().any(|c| c.is_element());
                (item.is_none() || !shown).then_some("enabled")
            }
            // Of a scale, a weight or both, for a symbol by name (11 probes).
            "buttonConfiguration" => children(n, "preferredSymbolConfiguration")
                .next()
                .filter(|c| c.attribute("configurationType").is_some() || n.attribute("image").is_none())
                .map(|_| "preferredSymbolConfiguration"),
            "imageReference" if !reference_shown(n) => Some("settings"),
            "preferredSymbolConfiguration" if n.attribute("configurationType").is_none() && n.parent().is_some_and(|p| p.has_tag_name("state") && p.attribute("image").is_none()) => Some("a missing type"),
            _ => None,
        };
        if let Some(what) = what {
            return fail(format!("{what} on this <{tag}> is not supported by this ibtool"));
        }
        if let Some(cell) = n.ancestors().find(|a| a.has_tag_name("tableViewCell")) {
            let place = cell_place(cell);
            if let Some((_, what, _)) = CELL_PLACES.iter().find(|(t, what, places)| *t == tag && !places.contains(&place) && has_part(n, what)) {
                let what = what.split('=').next().unwrap_or(what);
                return fail(format!("{what} on <{tag}> of a {place} cell is not supported by this ibtool"));
            }
            // A layout guide of a view in it: in a xib (three corpus xibs,
            // 12 probes) and, a plain, stack or scroll view's, in a
            // prototype (15 probes).
            if tag == "viewLayoutGuide" && n.parent() != Some(cell) {
                let known = n.parent().is_some_and(|p| matches!(p.tag_name().name(), "view" | "stackView" | "scrollView"));
                if !(place == "xib" || (place == "prototype" && known)) {
                    return fail(format!("a layout guide in a {place} cell's views is not supported by this ibtool"));
                }
            }
        }
    }
    Ok(())
}

/// A xib's platform, by its document type: tvOS's or iOS's.
fn xib_platform(root: Node) -> Platform {
    if root.attribute("type") == Some("com.apple.InterfaceBuilder.AppleTV.XIB") { Platform::Tvos } else { Platform::Ios }
}

/// Refuses a document deploying before iOS 8 (`<deployment version>`
/// below 0x800): Xcode compiles a xib's into a nib directory for each
/// idiom (`out~iphone.nib/runtime.nib` and `objects-8.0+.nib`), with or
/// without size class variations (a probe and a corpus xib).
pub fn refuse_before_ios8(root: Node) -> Result<(), String> {
    let deployment = children(root, "dependencies").flat_map(|d| children(d, "deployment")).find_map(|d| d.attribute("version"));
    if let Some(v) = deployment {
        if v.parse::<u32>().map_err(|_| format!("deployment version {v} is not supported by this ibtool"))? < 0x800 {
            return fail("a document deploying before iOS 8 is not supported by this ibtool");
        }
    }
    Ok(())
}

/// A deployment target's major version (`None` without one).
fn target_major(minimum_deployment_target: Option<&str>) -> Result<Option<u32>, String> {
    minimum_deployment_target
        .map(|target| target.split('.').next().and_then(|m| m.parse::<u32>().ok()).ok_or_else(|| format!("not a deployment target: {target}")))
        .transpose()
}

/// Whether a xib's top-level object is laid out on the canvas below iOS 17
/// (unless it has a freeform size), by its element: a plain or scroll view
/// is, whatever its frame's size; controls, bars, cells and other views
/// keep their frames (30 element types probed at iOS 16, the view's and
/// those beside it alike; corpus xibs at iOS 12 and 16, a web view's
/// among them).
fn xib_on_canvas(view: Node) -> Result<bool, String> {
    match view.tag_name().name() {
        "view" | "scrollView" | "tableView" | "collectionView" | "textView" => Ok(true),
        "activityIndicatorView" | "button" | "collectionReusableView" | "collectionViewCell" | "imageView" | "label" | "mapView" | "navigationBar"
        | "pickerView" | "searchBar" | "segmentedControl" | "slider" | "stackView" | "tabBar" | "tableViewCell" | "textField" | "toolbar"
        | "visualEffectView" | "webView" | "wkWebView" => Ok(false),
        other => fail(format!("a device-less xib's top-level {other} below iOS 17 is not supported by this ibtool")),
    }
}

fn compile_document(xml: &str, minimum_deployment_target: Option<&str>, module: Option<&str>, localizable: bool, layout: Option<&XibLayout>) -> Result<Compiled, String> {
    let xib = layout.is_some();
    let responder_at = layout.map_or(0, |l| l.responder_at);
    let responder_last = responder_at > 0;
    let doc = Document::parse(xml).map_err(|e| e.to_string())?;
    let root = doc.root_element();
    let idiom = layout.and_then(|l| l.idiom);
    if idiom.is_none() {
        refuse_before_ios8(root)?;
    }
    let platform = match root.attribute("type") {
        Some("com.apple.InterfaceBuilder3.CocoaTouch.Storyboard.XIB") => Platform::Ios,
        Some("com.apple.InterfaceBuilder.AppleTV.Storyboard") => Platform::Tvos,
        _ => return fail("not an iOS or tvOS storyboard"),
    };
    check_places(root)?;
    check_holders(root)?;
    check_symbols(root)?;
    check_written(root, !xib, platform)?;
    // A xib has been checked as it was (xib.rs).
    if platform == Platform::Tvos && !xib {
        check_tvos(root)?;
    }
    // Without a <device>, Interface Builder lays an iOS scene out on its
    // generic canvas below iOS 17, and at the view's frame from iOS 17 on;
    // a tvOS one on the Apple TV, landscape, as if the document named it
    // (two corpus storyboards; compiled for anything but a TV, Xcode fails
    // on a tvOS storyboard: main.rs).
    let device = children(root, "device").next();
    let has_device = device.is_some() || platform == Platform::Tvos;
    let device_size = match device {
        // No orientation is portrait (one probe), on tvOS landscape (a
        // probe and a corpus storyboard).
        Some(d) => device_size(platform, attr(d, "id")?, d.attribute("orientation").unwrap_or(if platform == Platform::Tvos { "landscape" } else { "portrait" }))?,
        None if platform == Platform::Tvos => device_size(platform, "appleTV", "landscape")?,
        None => None,
    };
    // A document Xcode 5 saved for iOS 6 and earlier, as an Xcode 4 one.
    let xcode4 = root.attribute("version") == Some("2.0");
    if root.attribute("variant").is_some_and(|v| v != "6xAndEarlier" || !xcode4) {
        return fail("a document variant other than iOS 6 and earlier's in an Xcode 4 document is not supported by this ibtool");
    }
    let target = target_major(minimum_deployment_target)?;
    let before_17 = target.map(|t| t < 17);
    // A device Xcode doesn't know is the generic canvas below iOS 17 (a
    // corpus storyboard at iOS 16); from 17 its views take their frames.
    let generic_canvas = if has_device {
        device_size.is_none() && before_17.ok_or("a document on a device this ibtool doesn't know needs --minimum-deployment-target for this ibtool")?
    } else {
        let before_17 = before_17.ok_or("a storyboard without a device needs --minimum-deployment-target for this ibtool")?;
        // An Xcode 4 document's views are on it whatever the target (three
        // corpus storyboards).
        before_17 || xcode4
    };
    let color_matched = root.attribute("colorMatched") == Some("YES");
    let settings = Settings { platform, color_matched, localizable, target };
    let initial = root.attribute("initialViewController");
    let scenes = children(root, "scenes").next().ok_or("storyboard has no scenes")?;
    let scene_nodes: Vec<Node> = children(scenes, "scene").collect();
    // Navigation controllers, with their root view controllers' ids. One
    // that can be loaded (initial or identified) embeds its root
    // controller, whose view nib is then compiled even if nothing else
    // loads it.
    // Every controller's own nib's name, and the controllers only segues
    // make loadable.
    let controllers: Vec<Node> = scene_nodes.iter().filter_map(|s| segue::scene_controller(*s)).collect();
    // The views whose variations a view nib compiled; any other is refused.
    let mut varied: Vec<String> = Vec::new();
    let mut nib_names: HashMap<String, String> = HashMap::new();
    for c in &controllers {
        nib_names.insert(attr(*c, "id")?.to_string(), segue::nib_name(*c)?);
    }
    let reached = segue::segue_destinations(&controllers, initial)?;
    // An embed segue's destination is laid out at its container's size, and
    // so is every controller a segue leads to from it, unless one has a
    // freeform size of its own.
    let mut embedded: HashMap<&str, (f64, f64)> = HashMap::new();
    for container in root.descendants().filter(|d| d.has_tag_name("containerView")) {
        for sg in container.descendants().filter(|d| d.has_tag_name("segue")) {
            let destination = attr(sg, "destination")?;
            let kinds = ["viewController", "tableViewController", "collectionViewController", "viewControllerPlaceholder", "pageViewController"];
            if !controllers.iter().any(|c| c.attribute("id") == Some(destination) && kinds.contains(&c.tag_name().name())) {
                return fail("an embed segue to anything but a view, table view, collection view or page view controller is not supported by this ibtool");
            }
            let f = frame(container)?;
            if embedded.insert(destination, (f.w, f.h)).is_some() {
                return fail("a controller embedded more than once is not supported by this ibtool");
            }
        }
    }
    let mut queue: Vec<&str> = embedded.keys().copied().collect();
    while let Some(id) = queue.pop() {
        let size = embedded[id];
        let Some(c) = controllers.iter().find(|c| c.attribute("id") == Some(id)) else { continue };
        let segues = c.descendants().filter(|d| d.has_tag_name("segue") && !matches!(d.attribute("kind"), Some("relationship" | "unwind" | "embed")));
        for sg in segues {
            let destination = attr(sg, "destination")?;
            if !controllers.iter().any(|c| c.attribute("id") == Some(destination) && matches!(c.tag_name().name(), "viewController" | "tableViewController" | "collectionViewController")) {
                return fail("a segue from an embedded controller to anything but a view or table view controller is not supported by this ibtool");
            }
            match embedded.get(destination) {
                Some(other) if *other != size => return fail("a controller laid out at two containers' sizes is not supported by this ibtool"),
                Some(_) => {}
                None => {
                    embedded.insert(destination, size);
                    queue.push(destination);
                }
            }
        }
    }
    let mut navs = Vec::new();
    let mut rootless = Vec::new();
    let mut parents = Vec::new();
    for (index, scene_node) in scene_nodes.iter().enumerate() {
        if let Some(nav) = scene_node.descendants().find(|d| d.has_tag_name("navigationController")) {
            let nav_id = attr(nav, "id")?;
            let loadable = initial == Some(nav_id) || nav.attribute("storyboardIdentifier").is_some() || reached.contains(nav_id);
            match navigation_root(nav)? {
                Some(root_id) => navs.push((index, nav, root_id, loadable)),
                None => rootless.push((index, nav, loadable)),
            }
        }
        let parent = scene_node.descendants().find_map(|d| match d.tag_name().name() {
            "tabBarController" => Some((parent::Kind::Tab, d)),
            "splitViewController" => Some((parent::Kind::Split, d)),
            _ => None,
        });
        if let Some((kind, node)) = parent {
            let kids = parent::children_of(kind, node)?;
            let id = attr(node, "id")?;
            let loadable = initial == Some(id) || node.attribute("storyboardIdentifier").is_some() || reached.contains(id);
            parents.push((index, kind, node, kids, loadable));
        }
    }
    // A loadable navigation controller's root container is loaded with it.
    for p in parents.iter_mut() {
        let id = p.2.attribute("id");
        if navs.iter().any(|n| Some(n.2) == id && n.3) {
            p.4 = true;
        }
    }
    // A loadable tab bar or split view controller holds its children, and
    // the roots of those that are navigation controllers.
    let held_children: HashSet<&str> = parents.iter().filter(|p| p.4).flat_map(|p| p.3.iter().map(|k| k.1)).collect();
    let in_held_nav = |id: &str| navs.iter().any(|n| n.2 == id && held_children.contains(attr(n.1, "id").unwrap_or("")));
    // Each scene's files and Info.plist entry, by scene.
    let mut outputs: Vec<(usize, Vec<(String, Vec<u8>)>, Option<(String, bool, bool)>)> = Vec::new();
    let mut roots: HashMap<&str, RootController> = HashMap::new();
    // Storyboard references by nib name, with what they refer to, and
    // their placeholders' ids.
    let mut references: Vec<(String, cf::Value)> = Vec::new();
    let mut reference_ids: Vec<&str> = Vec::new();
    for (index, scene_node) in scene_nodes.iter().enumerate() {
        let scene_node = *scene_node;
        only_children(scene_node, &["objects", "point"])?;
        let objects_node = children(scene_node, "objects").next().ok_or("scene without objects")?;
        only_children(objects_node, &[
            "viewController", "tableViewController", "collectionViewController", "navigationController", "tabBarController", "splitViewController", "placeholder",
            "exit", "viewControllerPlaceholder", "tapGestureRecognizer", "panGestureRecognizer", "swipeGestureRecognizer", "pongPressGestureRecognizer", "pageViewController",
            "hostingController", "customObject", "tableViewCell", "view", "label", "button", "textField", "imageView", "tableView",
            "collectionView", "webView", "wkWebView",
        ])?;
        // A xib's table view cells and views beside its view (xib.rs).
        let extra_roots: Vec<Node> = objects_node
            .children()
            .filter(|c| c.has_tag_name("tableViewCell") || (xib && c.has_tag_name("customObject")) || crate::xib::BESIDE_VIEWS.contains(&c.tag_name().name()))
            .collect();
        // A storyboard scene's views beside its controller are its
        // controller's nib's (below); cells and custom objects aren't.
        if let Some(r) = extra_roots.iter().find(|r| !xib && !crate::xib::BESIDE_VIEWS.contains(&r.tag_name().name())) {
            return fail(format!("<{}> inside <objects> is not supported by this ibtool", r.tag_name().name()));
        }
        let scene_roots: Vec<Node> = if xib { Vec::new() } else { extra_roots.clone() };
        // An exit is Interface Builder's alone; the unwind segues to it
        // compile to templates of their own.
        for exit in children(objects_node, "exit") {
            only_attributes(exit, &[("id", None), ("userLabel", Some("Exit")), ("sceneMemberID", Some("exit"))])?;
            let id = attr(exit, "id")?;
            let unwinds = |d: Node| d.has_tag_name("segue") && d.attribute("kind") == Some("unwind") && d.attribute("destination") == Some(id);
            if scene_node.document().descendants().any(|d| d != exit && !unwinds(d) && d.attributes().any(|a| a.value() == id)) {
                return fail("an exit referred to other than by an unwind segue is not supported by this ibtool");
            }
        }
        // A storyboard reference a segue leads to is a placeholder in a nib
        // of its own, which the Info.plist resolves; one nothing leads to
        // compiles to nothing.
        // A page view controller, identified, without pages of its own: its
        // nib holds it, swapped in, with its identifier, archived-view
        // setting, transition style (page curl 0, scroll 1), navigation
        // orientation (horizontal 0, vertical 1), spine location (none 0,
        // min 1, mid 2, max 3) and page spacing, a whole number (seven
        // probes).
        if let Some(page) = children(objects_node, "pageViewController").next() {
            only_attributes(page, &[
                ("storyboardIdentifier", None), ("autoresizesArchivedViewToFullSize", Some("NO")), ("transitionStyle", None), ("pageSpacing", None),
                ("navigationOrientation", None), ("spineLocation", None), ("customClass", None), ("customModule", None), ("customModuleProvider", None),
                ("id", None), ("sceneMemberID", Some("viewController")),
            ])?;
            for c in page.children().filter(|c| c.is_element()) {
                if !matches!(c.tag_name().name(), "navigationItem" | "connections" | "simulatedNavigationBarMetrics") {
                    return fail(format!("<{}> inside <pageViewController> is not supported by this ibtool", c.tag_name().name()));
                }
            }
            let id = attr(page, "id")?;
            let identifier = page.attribute("storyboardIdentifier");
            if identifier.is_none() && !reached.contains(id) {
                return fail("a page view controller without a storyboard identifier or a segue to it is not supported by this ibtool");
            }
            if initial == Some(id) {
                return fail("an initial page view controller is not supported by this ibtool");
            }
            let pick = |a: &str, values: &[(&str, i64)]| -> Result<i64, String> {
                let v = attr(page, a)?;
                values.iter().find(|(n, _)| *n == v).map(|(_, c)| *c).ok_or_else(|| format!("{a}=\"{v}\" on <pageViewController> is not supported by this ibtool"))
            };
            let transition = pick("transitionStyle", &[("pageCurl", 0), ("scroll", 1)])?;
            let orientation = pick("navigationOrientation", &[("horizontal", 0), ("vertical", 1)])?;
            let spine = pick("spineLocation", &[("none", 0), ("min", 1), ("mid", 2), ("max", 3)])?;
            let spacing = number(page.attribute("pageSpacing").unwrap_or("0"))?;
            if spacing.fract() != 0.0 || spacing < 0.0 {
                return fail("a page view controller's fractional page spacing is not supported by this ibtool");
            }
            let mut nib = Nib::new(settings);
            let owner = proxy(&mut nib, "IBFilesOwner", "owner");
            let responder = proxy(&mut nib, "IBFirstResponder", "responder");
            let storyboard = proxy(&mut nib, "UIStoryboardPlaceholder", "storyboard");
            // Its navigation item first, as a plain controller's in its nib:
            // listed after it with its title view and bar button items, the
            // controller's outlets to its views after its storyboard outlet,
            // their actions after `sceneViewController` (two corpus
            // storyboards).
            let mut values = Vec::new();
            let mut page_objects = Vec::new();
            let mut page_outlets = Vec::new();
            let mut page_events = Vec::new();
            if let Some(item) = child(page, "navigationItem", "navigationItem") {
                let parts = navigation_item_with(&mut nib, item, "navigation item", id, None)?;
                if !parts.segues.is_empty() || !parts.responder_actions.is_empty() || !parts.pairs.is_empty() {
                    return fail("a page view controller's bar button items' segues are not supported by this ibtool");
                }
                values.push(("UINavigationItem", parts.value));
                page_objects.push(reference("navigation item"));
                page_objects.extend(parts.bar_items.iter().map(|b| reference(b.clone())));
                page_objects.extend(parts.title_parts.iter().map(|b| reference(b.clone())));
                page_events = bar_events(&mut nib, &parts.bar_items, &parts.actions, &[], &[], "controller")?;
                let views: Vec<String> = parts.bar_items.iter().chain(&parts.title_parts).filter(|b| b.starts_with("view ")).cloned().collect();
                for c in children(page, "connections") {
                    only_children(c, &["outlet"])?;
                    for o in children(c, "outlet") {
                        only_attributes(o, &[("property", None), ("destination", None), ("id", None)])?;
                        let destination = view_name(attr(o, "destination")?);
                        if !views.contains(&destination) {
                            return fail("a page view controller's outlets to anything but its navigation item's views are not supported by this ibtool");
                        }
                        page_outlets.push((attr(o, "property")?.to_string(), destination));
                    }
                }
                page_outlets.sort();
            } else if children(page, "connections").next().is_some() {
                return fail("a page view controller's connections without a navigation item are not supported by this ibtool");
            }
            if let Some(identifier) = identifier {
                values.push(("UIStoryboardIdentifier", nib.string(identifier)));
            }
            if page.attribute("autoresizesArchivedViewToFullSize").is_some() {
                values.push(("UIAutoresizesArchivedViewToFullSize", Value::Bool(false)));
            }
            values.extend([
                ("UITransitionStyle", Value::Int(transition)),
                ("UINavigationOrientation", Value::Int(orientation)),
                ("UISpineLocation", Value::Int(spine)),
                ("UIPageSpacing", Value::Int(spacing as i64)),
            ]);
            // Swapped in for a custom class.
            let class = if identifier.is_some() || page.attribute("customClass").is_some() {
                let class = runtime_class_name(page, module, "UIPageViewController")?;
                values.push(("UIClassName", nib.string(&class)));
                values.push(("UIOriginalClassName", nib.string("UIPageViewController")));
                "UIClassSwapper"
            } else {
                "UIPageViewController"
            };
            let controller = Value::New(Object::new(class, values).named("controller"));
            let mut objects = vec![reference("owner"), reference("responder"), reference("storyboard"), reference("controller")];
            objects.extend(page_objects);
            let mut connections = vec![outlet(&mut nib, "storyboard", "controller", "storyboard")];
            for (property, view) in &page_outlets {
                connections.push(outlet(&mut nib, property, "controller", view));
            }
            connections.push(outlet(&mut nib, "sceneViewController", "owner", "controller"));
            connections.extend(page_events);
            let root = root_object(&mut nib, vec![owner, responder, storyboard, controller], objects, connections);
            let name = nib_names.get(id).ok_or("a page view controller's nib")?;
            outputs.push((index, vec![(format!("{name}.nib"), nib::archive(root)?)], Some(identifier.map_or((name.clone(), false, false), |i| (i.to_string(), false, true)))));
            continue;
        }
        // A SwiftUI hosting controller a segue leads to: a nib named
        // `UIHostingController-<id>` holding a plain view controller (swapped
        // in for a custom class) with no view of its own, and its empty
        // navigation item after it in the objects (three probes, two corpus
        // storyboards). Identified, initial or embedded ones, its own
        // segues and anything else inside it are refused.
        if let Some(host) = children(objects_node, "hostingController").next() {
            only_attributes(host, &[
                ("id", None), ("customClass", None), ("customModule", None), ("customModuleProvider", None), ("sceneMemberID", Some("viewController")),
            ])?;
            only_children(host, &["navigationItem"])?;
            let id = attr(host, "id")?;
            if initial == Some(id) || host.document().descendants().any(|d| d.has_tag_name("segue") && d.attribute("kind") == Some("relationship") && d.attribute("destination") == Some(id)) {
                return fail("an initial or contained hosting controller is not supported by this ibtool");
            }
            if !reached.contains(id) {
                continue;
            }
            let mut nib = Nib::new(settings);
            let owner = proxy(&mut nib, "IBFilesOwner", "owner");
            let responder = proxy(&mut nib, "IBFirstResponder", "responder");
            let storyboard = proxy(&mut nib, "UIStoryboardPlaceholder", "storyboard");
            let mut values = Vec::new();
            let item = children(host, "navigationItem").next();
            if let Some(item) = item {
                only_attributes(item, &[("key", Some("navigationItem")), ("id", None)])?;
                only_children(item, &[])?;
                let groups = nib.empty_array();
                let object = Object::new("UINavigationItem", vec![("UICenterItemGroups", groups), ("UILargeTitleDisplayMode", Value::Int(0))]);
                values.push(("UINavigationItem", Value::New(object.named("navigation item"))));
            }
            // Swapped in for a custom class, or as a plain view controller
            // when a segue to it names a creation selector (two probes).
            let created = host.document().descendants().any(|d| d.has_tag_name("segue") && d.attribute("destination") == Some(id) && d.attribute("destinationCreationSelector").is_some());
            let controller = if host.attribute("customClass").is_some() || created {
                let class = runtime_class_name(host, module, "UIViewController")?;
                values.push(("UIClassName", nib.string(&class)));
                values.push(("UIOriginalClassName", nib.string("UIViewController")));
                Object::new("UIClassSwapper", values)
            } else {
                Object::new("UIViewController", values)
            };
            let mut objects = vec![reference("owner"), reference("responder"), reference("storyboard"), reference("controller")];
            if item.is_some() {
                objects.push(reference("navigation item"));
            }
            let connections = vec![outlet(&mut nib, "storyboard", "controller", "storyboard"), outlet(&mut nib, "sceneViewController", "owner", "controller")];
            let root = root_object(&mut nib, vec![owner, responder, storyboard, Value::New(controller.named("controller"))], objects, connections);
            let name = segue::nib_name(host)?;
            outputs.push((index, vec![(format!("{name}.nib"), nib::archive(root)?)], Some((name, false, false))));
            continue;
        }
        if let Some(placeholder) = children(objects_node, "viewControllerPlaceholder").next() {
            only_attributes(placeholder, &[
                ("storyboardName", None), ("referencedIdentifier", None), ("bundleIdentifier", None), ("id", None), ("sceneMemberID", Some("viewController")),
            ])?;
            only_children(placeholder, &["navigationItem"])?;
            // An empty navigation item is a `UINavigationItem` after the
            // placeholder in the objects (RxSwift's example, 15 references).
            let navigation_item = children(placeholder, "navigationItem").next();
            if let Some(item) = navigation_item {
                only_attributes(item, &[("key", Some("navigationItem")), ("id", None)])?;
                only_children(item, &[])?;
            }
            let id = attr(placeholder, "id")?;
            if initial == Some(id) {
                return fail("an initial storyboard reference is not supported by this ibtool");
            }
            if !reached.contains(id) {
                continue;
            }
            let name = segue::nib_name(placeholder)?;
            let mut nib = Nib::new(settings);
            let owner = proxy(&mut nib, "IBFilesOwner", "owner");
            let responder = proxy(&mut nib, "IBFirstResponder", "responder");
            let storyboard = proxy(&mut nib, "UIStoryboardPlaceholder", "storyboard");
            let identifier = nib.string(&name);
            let controller = Value::New(Object::new("UIStoryboardViewControllerPlaceholder", vec![("UIStoryboardIdentifier", identifier)]).named("controller"));
            let mut objects = vec![reference("owner"), reference("responder"), reference("storyboard"), reference("controller")];
            if navigation_item.is_some() {
                let groups = nib.empty_array();
                objects.push(Value::New(Object::new("UINavigationItem", vec![("UICenterItemGroups", groups), ("UILargeTitleDisplayMode", Value::Int(0))])));
            }
            let connections = vec![outlet(&mut nib, "sceneViewController", "owner", "controller")];
            let root = root_object(&mut nib, vec![owner, responder, storyboard, controller], objects, connections);
            outputs.push((index, vec![(format!("{name}.nib"), nib::archive(root)?)], Some((name.clone(), false, false))));
            let mut target = Vec::new();
            if let Some(bundle) = placeholder.attribute("bundleIdentifier") {
                target.push(("UIReferencedBundleIdentifier", cf::Value::string(bundle)));
            }
            if let Some(controller) = placeholder.attribute("referencedIdentifier") {
                target.push(("UIReferencedControllerIdentifier", cf::Value::string(controller)));
            }
            target.push(("UIReferencedStoryboardName", cf::Value::string(attr(placeholder, "storyboardName")?)));
            references.push((name, cf::Value::dict(target)));
            reference_ids.push(id);
            continue;
        }
        if ["navigationController", "tabBarController", "splitViewController"].iter().any(|t| children(objects_node, t).next().is_some()) {
            continue;
        }
        let vc = objects_node
            .children()
            .find(|c| matches!(c.tag_name().name(), "viewController" | "tableViewController" | "collectionViewController"))
            .ok_or("scene without a view controller")?;
        // A table view controller's view is its table.
        let is_table = vc.has_tag_name("tableViewController");
        let is_collection = vc.has_tag_name("collectionViewController");
        // A table or collection view is the controller's root view.
        let is_list = is_table || is_collection;
        let view_key = match vc.tag_name().name() {
            "tableViewController" => "tableView",
            "collectionViewController" => "collectionView",
            // A xib's top-level reusable view, as its controller's view
            // (xib.rs).
            _ if xib && children(vc, "collectionReusableView").next().is_some() => "collectionReusableView",
            // A SceneKit view as the controller's view (Xcode's game
            // templates).
            _ if children(vc, "sceneKitView").next().is_some() => "sceneKitView",
            // ARKit's, an SCNView compiled as one (a corpus storyboard).
            _ if children(vc, "arscnView").next().is_some() => "arscnView",
            // A scroll view as the controller's view (a corpus storyboard).
            _ if !xib && children(vc, "scrollView").any(|v| v.attribute("key") == Some("view")) => "scrollView",
            _ => "view",
        };
        let original_class = segue::original_class(vc);
        let mut allowed = vec![
            ("id", None), ("customClass", None), ("customModule", None), ("customModuleProvider", None),
            ("storyboardIdentifier", None), ("useStoryboardIdentifierAsRestorationIdentifier", Some("YES")), ("title", None),
            ("clearsSelectionOnViewWillAppear", Some("NO")), ("userLabel", None), ("restorationIdentifier", None),
            ("autoresizesArchivedViewToFullSize", Some("NO")), ("sceneMemberID", Some("viewController")),
        ];
        allowed.extend(CONTROLLER_SETTINGS);
        only_attributes(vc, &allowed)?;
        if !is_table && vc.attribute("clearsSelectionOnViewWillAppear").is_some() {
            if is_collection {
                return fail("the clearsSelectionOnViewWillAppear attribute of <collectionViewController> is not supported by this ibtool");
            }
            return fail("the clearsSelectionOnViewWillAppear attribute of <viewController> is not supported by this ibtool");
        }
        let class_name = runtime_class_name(vc, module, original_class)?;
        only_children(vc, &[
            view_key, "layoutGuides", "connections", "navigationItem", "tabBarItem", "size", "toolbarItems", "extendedEdge", "userDefinedRuntimeAttributes",
            "refreshControl", "value",
        ])?;
        if !is_table && children(vc, "refreshControl").next().is_some() {
            return fail("a refresh control outside a table view controller is not supported by this ibtool");
        }
        // Empty toolbar items change nothing compiled; others are compiled
        // into the controller's nib (below).
        for t in children(vc, "toolbarItems") {
            only_children(t, &["barButtonItem"])?;
        }
        if children(vc, "size").any(|s| s.attribute("key") != Some("freeformSize")) {
            return fail("sizes other than a freeform size inside <viewController> are not supported by this ibtool");
        }
        let vc_id = attr(vc, "id")?;
        let view = children(vc, view_key).next().ok_or("view controller without a view")?;
        if is_list && children(vc, "layoutGuides").next().is_some() {
            return fail("a table or collection view controller with layout guides is not supported by this ibtool");
        }
        if !is_list {
            only_children(view, &[
                "rect", "autoresizingMask", "viewLayoutGuide", "color", "subviews", "constraints", "connections", "userDefinedRuntimeAttributes", "edgeInsets",
                "directionalEdgeInsets", "accessibility",
            ])?;
            only_attributes(view, &[
                ("key", Some("view")), ("contentMode", None), ("insetsLayoutMarginsFromSafeArea", None),
                ("layoutMarginsFollowReadableWidth", Some("YES")), ("preservesSuperviewLayoutMargins", Some("YES")), ("opaque", Some("NO")),
                ("clearsContextBeforeDrawing", Some("NO")), ("customClass", None), ("customModule", None), ("customModuleProvider", None), ("id", None),
                ("autoresizesSubviews", Some("NO")), ("clipsSubviews", Some("YES")), ("restorationIdentifier", None),
                ("userInteractionEnabled", Some("NO")), ("multipleTouchEnabled", Some("YES")), ("reuseIdentifier", None), ("tag", None),
                // A simulated app context is Interface Builder's alone (one
                // probe).
                ("simulatedAppContext", None),
                ("showsHorizontalScrollIndicator", Some("NO")), ("showsVerticalScrollIndicator", Some("NO")), ("alwaysBounceVertical", Some("YES")),
                ("alwaysBounceHorizontal", Some("YES")), ("pagingEnabled", Some("YES")), ("bouncesZoom", Some("NO")),
                ("directionalLockEnabled", Some("YES")), ("minimumZoomScale", None), ("maximumZoomScale", None),
                ("bounces", Some("NO")), ("scrollEnabled", Some("NO")), ("delaysContentTouches", Some("NO")), ("canCancelContentTouches", Some("NO")),
                ("keyboardDismissMode", None), ("indicatorStyle", None), ("contentInsetAdjustmentBehavior", None),
            ])?;
            if !view.has_tag_name("scrollView") && SCROLLING.iter().any(|a| view.attribute(*a).is_some()) {
                return fail("scrolling attributes on a <view> are not supported by this ibtool");
            }
            if view.has_tag_name("scrollView") && children(view, "viewLayoutGuide").any(|g| g.attribute("key") != Some("safeArea")) {
                return fail("a root scroll view's content or frame layout guide is not supported by this ibtool");
            }
        }
        let view_id = attr(view, "id")?;
        let root_name = view_name(view_id);

        let mut scene = Scene::new(vc_id, module, view, None);
        scene.lists_toolbar_items = true;
        // The gesture recognizers, which the view nib reaches through the
        // first placeholders.
        let recognizers: Vec<Node> = objects_node.children().filter(|c| c.tag_name().name().ends_with("GestureRecognizer")).collect();
        // A collection view controller's are its collection view's (a
        // corpus storyboard); a table view controller's aren't established.
        if !recognizers.is_empty() && is_table {
            return fail("a gesture recognizer in a table view controller's scene is not supported by this ibtool");
        }
        scene.gestures = recognizers.iter().map(|r| attr(*r, "id").map(str::to_string)).collect::<Result<_, _>>()?;
        // Custom objects (`<customObject>`), of a custom class, top-level
        // in the controller's nib as the recognizers are: those the view's
        // outlets name are reached through placeholders after the
        // recognizers', in reverse document order (eight probes).
        // A xib's are top-level objects of its nib instead (below).
        let custom_objects: Vec<Node> = objects_node.children().filter(|c| c.has_tag_name("customObject") && !xib).collect();
        for o in &custom_objects {
            only_attributes(*o, &[("id", None), ("customClass", None), ("customModule", None), ("customModuleProvider", None)])?;
            if o.attribute("customClass").is_none() || o.children().any(|c| c.is_element()) {
                return fail("a custom object without a custom class, or with connections of its own, is not supported by this ibtool");
            }
        }
        if !custom_objects.is_empty() && is_list {
            return fail("a custom object in a table or collection view controller's scene is not supported by this ibtool");
        }
        let named_by_view = |id: &str| view.descendants().any(|d| d.has_tag_name("outlet") && d.attribute("destination") == Some(id));
        let referenced: Vec<&str> = custom_objects.iter().rev().filter_map(|o| o.attribute("id")).filter(|id| named_by_view(id)).collect();
        if view.descendants().any(|d| d.has_tag_name("outletCollection") && custom_objects.iter().any(|o| o.attribute("id") == d.attribute("destination"))) {
            return fail("an outlet collection of custom objects is not supported by this ibtool");
        }
        // The recognizers' and objects' placeholders: the recognizers', then
        // the objects', the controller's after them, but before the
        // objects' when its outlets reach into the view (twelve probes).
        // Only recognizers a view has get placeholders; one no view has is
        // the controller's nib's alone, kept alive there (one probe).
        let attached: Vec<&str> = recognizers
            .iter()
            .filter_map(|r| r.attribute("id"))
            .filter(|id| vc.descendants().any(|d| d.has_tag_name("outletCollection") && d.attribute("property") == Some("gestureRecognizers") && d.attribute("destination") == Some(*id)))
            .collect();
        let gesture = attached.len() + referenced.len();
        for g in children(vc, "layoutGuides") {
            only_children(g, &["viewControllerLayoutGuide"])?;
            for guide in children(g, "viewControllerLayoutGuide") {
                let kind = match attr(guide, "type")? {
                    "top" => "top",
                    "bottom" => "bottom",
                    other => return fail(format!("layout guide type {other} is not supported by this ibtool")),
                };
                scene.guides.push((attr(guide, "id")?, kind));
            }
        }
        if scene.guides.iter().map(|g| g.1).collect::<Vec<_>>() != ["top", "bottom"] && !scene.guides.is_empty() {
            return fail("layout guides other than a top and a bottom one are not supported by this ibtool");
        }
        let safe_area = children(view, "viewLayoutGuide").find(|g| g.attribute("key") == Some("safeArea"));
        // A document using safe areas gives every root view a safe-area
        // guide, the same whether or not its view lists one (three probes).
        // A xib's view has one only when it lists it (two of the corpus's).
        // A SceneKit view has no layout guides at all (two corpus
        // storyboards); one listing a guide or holding subviews is refused.
        let scenekit = view.has_tag_name("sceneKitView") || view.has_tag_name("arscnView");
        if scenekit && (safe_area.is_some() || children(view, "subviews").next().is_some()) {
            return fail("a root SceneKit view with a safe-area guide or subviews is not supported by this ibtool");
        }
        let uses_safe_areas = !xib && !scenekit && view.document().root_element().attribute("useSafeAreas") == Some("YES");
        // So does one with legacy guides, beside them, listed or not (three
        // probes: a launch screen with both, and with each alone).
        let has_safe_area = safe_area.is_some() || uses_safe_areas;
        // A view with neither gets the legacy guides, as if the document
        // listed them, when it uses Auto Layout (two probes, one of the
        // corpus's), and none without (one of the corpus's).
        let autolayout = view.document().root_element().attribute("useAutolayout") == Some("YES");
        // A xib's view gets none (36 of the corpus's).
        // A document saved for iOS 6 and earlier gets none either (two
        // corpus storyboards).
        let ios6 = view.document().root_element().attribute("variant") == Some("6xAndEarlier");
        // On tvOS a view gets them beside a safe-area guide too (17
        // probes, the TV App template's launch screen among them).
        let tv = platform == Platform::Tvos;
        if !is_list && (!has_safe_area || tv) && scene.guides.is_empty() && autolayout && !xib && !scenekit && !ios6 {
            scene.guides = vec![("implicit top guide", "top"), ("implicit bottom guide", "bottom")];
        }
        // Without Auto Layout a subview's default mask isn't the usual one
        // (40, not 36: one probe), so one without a mask is refused.
        if !autolayout && view.descendants().any(|d| d.is_element() && d.parent().is_some_and(|p| p.has_tag_name("subviews")) && child(d, "autoresizingMask", "autoresizingMask").is_none()) {
            return fail("a subview without an autoresizing mask in a document without Auto Layout is not supported by this ibtool");
        }

        // Outlets from the view controller into its view, and its own
        // segues.
        let mut vc_outlets = Vec::new();
        // Outlets to the scene's gesture recognizers, (property, id).
        let mut gesture_outlets: Vec<(String, String)> = Vec::new();
        // Outlets to its navigation item's bar button items, (property, id).
        let mut bar_outlets: Vec<(String, String)> = Vec::new();
        // Outlets to the scene's custom objects, (property, id).
        let mut object_outlets: Vec<(String, String)> = Vec::new();
        // Outlets to its navigation item's custom views, (property, name).
        let mut item_outlets: Vec<(String, String)> = Vec::new();
        // Outlets into the scene's views beside the controller, (property,
        // name).
        let mut beside_outlets: Vec<(String, String)> = Vec::new();
        // Outlet collections: (property, collection class, views), by first
        // appearance, the views in document order.
        let mut vc_collections: Vec<(String, String, Vec<String>)> = Vec::new();
        let own_segues: Vec<Node> = children(vc, "connections").flat_map(|c| children(c, "segue")).collect();
        for c in children(vc, "connections") {
            only_children(c, &["outlet", "outletCollection", "segue"])?;
            for o in children(c, "outlet") {
                only_attributes(o, &[("property", None), ("destination", None), ("id", None)])?;
                // An outlet to a constraint is as one to a view (three
                // probes); one to a placeholder constraint, which the build
                // removes, is refused.
                let destination = attr(o, "destination")?;
                let target = vc.document().descendants().find(|d| d.is_element() && d.attribute("id") == Some(destination));
                // Into a view beside the controller: in the controller's nib.
                if let Some(t) = target.filter(|t| scene_roots.iter().any(|r| t.ancestors().any(|a| a == *r))) {
                    let name = if t.has_tag_name("constraint") { constraint_name(t)? } else { view_name(destination) };
                    beside_outlets.push((attr(o, "property")?.to_string(), name));
                    continue;
                }
                let name = match target {
                    Some(c) if c.has_tag_name("constraint") => {
                        if c.attribute("placeholder").is_some() {
                            return fail("an outlet to a placeholder constraint is not supported by this ibtool");
                        }
                        constraint_name(c)?
                    }
                    // One to a custom object is in the controller's nib too,
                    // after its storyboard outlet (three probes).
                    // A xib's is the owner's own outlet to its object.
                    Some(g) if g.has_tag_name("customObject") && !xib => {
                        object_outlets.push((attr(o, "property")?.to_string(), destination.to_string()));
                        continue;
                    }
                    // Xcode puts one to a gesture recognizer in the
                    // controller's nib, beside the recognizer (three probes).
                    Some(g) if g.tag_name().name().ends_with("GestureRecognizer") => {
                        gesture_outlets.push((attr(o, "property")?.to_string(), destination.to_string()));
                        continue;
                    }
                    // One to its own navigation item's bar button item is in
                    // its nib, by name after its storyboard outlet (a corpus
                    // storyboard).
                    Some(b) if b.has_tag_name("barButtonItem") && b.ancestors().find(|a| a.has_tag_name("navigationItem")).and_then(|i| i.parent_element()) == Some(vc) => {
                        bar_outlets.push((attr(o, "property")?.to_string(), destination.to_string()));
                        continue;
                    }
                    // So is one to its own toolbar items' bar button item, by
                    // name among them (a corpus storyboard's table view
                    // controller).
                    Some(b) if b.has_tag_name("barButtonItem") && b.parent_element().is_some_and(|t| t.has_tag_name("toolbarItems") && t.parent_element() == Some(vc)) => {
                        bar_outlets.push((attr(o, "property")?.to_string(), destination.to_string()));
                        continue;
                    }
                    // And one to a custom view of its navigation item's bar
                    // button items in the nib that holds the item, after
                    // the controller's storyboard outlet (two probes).
                    // One to a custom view of a toolbar in its view is in
                    // the view nib, as one to a view (a corpus storyboard).
                    Some(v) if v.attribute("key") == Some("customView") && v.ancestors().any(|a| a.has_tag_name("toolbar")) && v.ancestors().any(|a| a == vc) => view_name(destination),
                    // So is one to a toolbar's bar button item (a corpus
                    // storyboard).
                    Some(b) if b.has_tag_name("barButtonItem") && b.ancestors().any(|a| a.has_tag_name("toolbar")) && b.ancestors().any(|a| a == vc) => format!("toolbar item {destination}"),
                    Some(v) if v.parent_element().is_some_and(|p| p.has_tag_name("barButtonItem")) && v.attribute("key") == Some("customView") => {
                        let item = v.ancestors().find(|a| a.has_tag_name("navigationItem") || a.has_tag_name("toolbarItems"));
                        if item.and_then(|i| i.parent_element()) != Some(vc) {
                            return fail("an outlet to a custom view outside the controller's navigation item is not supported by this ibtool");
                        }
                        item_outlets.push((attr(o, "property")?.to_string(), view_name(destination)));
                        continue;
                    }
                    // So is one to its own navigation item's title view (a
                    // corpus storyboard's segmented control).
                    Some(v) if v.attribute("key") == Some("titleView") && v.parent_element().is_some_and(|i| i.has_tag_name("navigationItem") && i.parent_element() == Some(vc)) => {
                        item_outlets.push((attr(o, "property")?.to_string(), view_name(destination)));
                        continue;
                    }
                    _ => view_name(destination),
                };
                vc_outlets.push((attr(o, "property")?.to_string(), name));
            }
            for o in children(c, "outletCollection") {
                only_attributes(o, &[("property", None), ("destination", None), ("collectionClass", None), ("id", None)])?;
                let (property, class) = (attr(o, "property")?, o.attribute("collectionClass").unwrap_or("NSArray"));
                if !matches!(class, "NSArray" | "NSMutableArray") {
                    return fail(format!("an outlet collection of class {class} is not supported by this ibtool"));
                }
                // Of constraints as of views (the outlets' rule).
                let id = attr(o, "destination")?;
                let destination = match vc.document().descendants().find(|d| d.is_element() && d.attribute("id") == Some(id)) {
                    Some(c) if c.has_tag_name("constraint") => {
                        if c.attribute("placeholder").is_some() {
                            return fail("an outlet collection of a placeholder constraint is not supported by this ibtool");
                        }
                        constraint_name(c)?
                    }
                    _ => view_name(id),
                };
                match vc_collections.iter_mut().find(|c| c.0 == property) {
                    Some(c) if c.1 == class => c.2.push(destination),
                    Some(_) => return fail("an outlet collection of two classes is not supported by this ibtool"),
                    None => vc_collections.push((property.to_string(), class.to_string(), vec![destination])),
                }
            }
        }

        let mut nib = Nib::new(settings);
        nib.xib = xib;
        nib.idiom = idiom;
        // A controller's freeform size (`<size key="freeformSize">`, the
        // simulated metrics' own size) replaces the device's or the generic
        // canvas's, but not the frame a device-less view from iOS 17 keeps,
        // nor a device Xcode doesn't know's from iOS 17 (three probes; below,
        // on the generic canvas, it does: a corpus storyboard).
        let freeform = match child(vc, "size", "freeformSize") {
            Some(_) if has_device && device_size.is_none() && !generic_canvas => None,
            Some(s) => Some((number(attr(s, "width")?)?, number(attr(s, "height")?)?)),
            None => None,
        };
        // The generic canvas is size classes' 600x600; without them, the
        // default device's 393x852.
        let traits = root.attribute("useTraitCollections") == Some("YES");
        // A xib's top-level object keeps its frame from iOS 17; below, one
        // laid out on the canvas (`xib_on_canvas`) without a freeform size
        // keeps its origin at the device's size, or without a device the
        // generic canvas's (eleven probes at iOS 16 and 18, offset or not,
        // in either orientation).
        let xib_frame = |n: Node| -> Result<Frame, String> {
            let f = frame(n)?;
            let freeform = layout.is_some_and(|l| l.freeform.iter().any(|id| Some(id.as_str()) == n.attribute("id")));
            if !xib || freeform || before_17 == Some(false) || !xib_on_canvas(n)? {
                return Ok(f);
            }
            let (w, h) = match device_size {
                _ if before_17.is_none() => return fail("a xib's view without a freeform size needs --minimum-deployment-target for this ibtool"),
                Some(size) => size,
                None if has_device => return fail("a xib's view on a device this ibtool doesn't know, below iOS 17, is not supported by this ibtool"),
                None if traits => (600.0, 600.0),
                None if root.attribute("targetRuntime") == Some("iOS.CocoaTouch.iPad") => return fail("an iPad xib's view without trait collections below iOS 17 is not supported by this ibtool"),
                None => (393.0, 852.0),
            };
            Ok(Frame { x: f.x, y: f.y, w, h })
        };
        let f = match (generic_canvas, has_device, device_size, freeform) {
            // A xib's view keeps its frame, whatever the device, from iOS
            // 17 (nine of the corpus's); below, see `xib_frame`.
            _ if xib && frame_node(view).is_some() => xib_frame(view)?,
            (true, _, _, None) | (false, true, Some(_), None) if embedded.contains_key(vc_id) => {
                let (w, h) = embedded[vc_id];
                Frame { x: 0.0, y: 0.0, w, h }
            }
            (false, false, _, _) | (false, true, None, None) if embedded.contains_key(vc_id) => {
                return fail("an embedded controller without a device or the generic canvas is not supported by this ibtool")
            }
            (true, _, _, None) if traits => Frame { x: 0.0, y: 0.0, w: 600.0, h: 600.0 },
            // An iPad document's (`iOS.CocoaTouch.iPad`) the default
            // iPad's, 820x1180 (a corpus storyboard).
            (true, _, _, None) if root.attribute("targetRuntime") == Some("iOS.CocoaTouch.iPad") => Frame { x: 0.0, y: 0.0, w: 820.0, h: 1180.0 },
            (true, _, _, None) => Frame { x: 0.0, y: 0.0, w: 393.0, h: 852.0 },
            (true, _, _, Some((w, h))) if traits => Frame { x: 0.0, y: 0.0, w, h },
            (true, _, _, Some(_)) => return fail("a freeform size without trait collections is not supported by this ibtool"),
            // On a device, the view keeps its frame's origin (three probes).
            (false, true, Some(_), Some((w, h))) | (false, true, Some((w, h)), None) => {
                let origin = frame_node(view).map(|_| frame(view)).transpose()?.map_or((0.0, 0.0), |o| (o.x, o.y));
                // Below iOS 17, at the origin whatever its frame's says (four
                // probe storyboards at iOS 12 to 16.4, a view at y 20 or 64,
                // below a bar or not).
                let origin = match before_17 {
                    _ if origin == (0.0, 0.0) => origin,
                    Some(false) => origin,
                    Some(true) if platform == Platform::Ios => (0.0, 0.0),
                    Some(true) => return fail("a root view off the origin on a device below version 17 on this platform is not supported by this ibtool"),
                    None => return fail("a root view off the origin on a device needs --minimum-deployment-target for this ibtool"),
                };
                Frame { x: origin.0, y: origin.1, w, h }
            }
            (false, true, None, Some(_)) => return fail("a freeform size with this device is not supported by this ibtool"),
            // Without a frame (and no device), the missing frame, as a
            // subview without one has (Flutter's accessibility launch
            // screen; two probes).
            (false, false, _, _) if frame_node(view).is_none() => missing_frame(view)?,
            (false, _, _, _) => frame(view)?,
        };
        if is_list && !vc_collections.is_empty() {
            return fail("a table or collection view controller's outlet collections are not supported by this ibtool");
        }
        if is_table && !gesture_outlets.is_empty() {
            return fail("a table or collection view controller's outlets to gesture recognizers are not supported by this ibtool");
        }
        let controller_first = !referenced.is_empty() && (!vc_outlets.is_empty() || !vc_collections.is_empty());
        // Beside recognizers, Xcode orders the controller's outlet
        // collections' connections among theirs at random from run to run
        // (a hash table's order: six probes and a corpus storyboard's two
        // runs), numbering the placeholders in that order. This ibtool puts
        // the collections first, so the controller's placeholder is the
        // first and the recognizers' follow, one order Xcode makes (a probe).
        // With one collection Xcode's order is stable, but which comes
        // first isn't established (two probes, ten runs each): refused.
        let collections_first = !vc_collections.is_empty() && !attached.is_empty();
        if collections_first && (vc_collections.len() == 1 || !referenced.is_empty()) {
            return fail("one outlet collection, or collections beside custom objects, beside gesture recognizers are not supported by this ibtool");
        }
        let gesture_base = usize::from(collections_first);
        let object_base = recognizers.len() + usize::from(controller_first);
        let controller_placeholder = if collections_first {
            1
        } else if controller_first {
            recognizers.len() + 1
        } else {
            gesture + 1
        };
        let (view_root, upstream_used) = if is_table {
            let (root, upstream_used, segues, listing, mut table_varied) = table::table_view_nib(settings, module, vc_id, view, &f, &vc_outlets, child(vc, "refreshControl", "refreshControl"))?;
            varied.append(&mut table_varied);
            scene.segues = segues;
            scene.segue_listing = listing;
            (root, upstream_used)
        } else if is_collection {
            // Its recognizers, all its collection view's, are listed by it
            // as a root view's are (a corpus storyboard).
            let gestures: Vec<String> = children(view, "connections")
                .flat_map(|c| children(c, "outletCollection"))
                .filter(|o| o.attribute("property") == Some("gestureRecognizers"))
                .map(|o| attr(o, "destination").map(str::to_string))
                .collect::<Result<_, _>>()?;
            if gestures.len() != recognizers.len() || attached.len() != recognizers.len() {
                return fail("a collection view controller's gesture recognizers other than its collection view's are not supported by this ibtool");
            }
            let (root, upstream_used, segues, mut collection_varied) = collection::collection_view_nib(settings, module, vc_id, view, &f, &vc_outlets, &gestures)?;
            varied.append(&mut collection_varied);
            scene.segues = segues;
            if !gestures.is_empty() {
                scene.gesture_views.push((view_name(attr(view, "id")?), gestures));
            }
            (root, upstream_used)
        } else {
            nib.variations = Some(Vec::new());
            // Laid out at another size than its frame's, the root view resizes
            // its subviews by their masks (`autoresize`), translating them
            // into constraints or not, constrained or not (six probes at iOS
            // 16 and 18, two corpus storyboards without size classes), but
            // for constrained ones on size classes' generic canvas, which
            // keep their frames (a probe and a corpus storyboard).
            let document = if frame_node(view).is_none() && !has_device { missing_frame(view)? } else { frame(view)? };
            LAID_OUT.with(|m| m.borrow_mut().clear());
            if (f.w, f.h) != (document.w, document.h) {
                let constrained = constrained_views(view);
                let keeps = |s: Node| generic_canvas && traits && s.attribute("id").is_some_and(|id| constrained.contains(&id));
                autoresize(view, (document.w, document.h), (f.w, f.h), &keeps)?;
            }
            // Without a mask, Interface Builder's default, flexible right
            // and bottom margins; an empty one is left out (four probes).
            let mask = match children(view, "autoresizingMask").next() {
                Some(m) => autoresizing_mask(m)?,
                None => 36,
            };
            let background = child(view, "color", "backgroundColor");
            if let Some(c) = children(view, "color").find(|c| !matches!(c.attribute("key"), Some("backgroundColor" | "tintColor"))) {
                return fail(format!("a root view's {} colour is not supported by this ibtool", c.attribute("key").unwrap_or("unkeyed")));
            }
            let tint = match child(view, "color", "tintColor") {
                Some(own) => Some(own),
                None => document_tint(view)?,
            };

            // The view's nib, in encoding order.
            let owner = proxy(&mut nib, "IBFilesOwner", "owner");
            let responder = proxy(&mut nib, "IBFirstResponder", "responder");
            let upstream_used = !vc_outlets.is_empty()
                || !vc_collections.is_empty()
                || view.descendants().any(|d| (d.has_tag_name("action") || d.has_tag_name("outlet")) && d.attribute("destination") == Some(vc_id));
            let (mut top, mut responder) = if responder_last { (vec![owner], Some(responder)) } else { (vec![owner, responder], None) };
            let mut objects = vec![reference("owner")];
            if !responder_last {
                objects.push(reference("responder"));
            }
            if upstream_used && !xib {
                top.push(proxy(&mut nib, &format!("UpstreamPlaceholder-{controller_placeholder}"), "upstream"));
                objects.push(reference("upstream"));
            }

            let mut values = Vec::new();
            geometry(&mut values, &f);
            let pairs = runtime_attributes(&mut nib, view, &root_name)?;
            scene.pairs.extend(pairs.into_iter().map(|p| (root_name.clone(), p)));
            // Its accessibility configuration, first in the objects' order
            // (one probe).
            accessibility(&mut nib, &mut scene, view, &root_name)?;
            let mut subview_values = Vec::new();
            let left_out = default_excluded_subviews(view)?;
            let mut deferred = Vec::new();
            for s in children(view, "subviews") {
                for c in s.children().filter(|c| c.is_element()) {
                    let value = subview(&mut nib, &mut scene, c)?;
                    // One its default variation leaves out isn't among its
                    // subviews: encoded where something first refers to it,
                    // its constraints (a corpus storyboard).
                    if c.attribute("id").is_some_and(|id| left_out.contains(&id)) {
                        deferred.push((crate::nib::DEFERRED, value));
                    } else {
                        subview_values.push(value);
                    }
                }
            }
            // Each control's segue has a placeholder of its own, after the
            // controller's.
            view_connections(&mut scene, view, &root_name)?;
            let numbered = gesture_order(&scene.gesture_views);
            if numbered.len() != attached.len() {
                return fail("a gesture recognizer listed by a view outside the controller's is not supported by this ibtool");
            }
            // Popover segues' placeholders come first, in reverse document
            // order, then the others in document order; their templates
            // stay listed in document order (six probes, one corpus
            // storyboard). Beside container views it isn't established.
            let is_popover = |id: &String| view.descendants().any(|d| d.has_tag_name("segue") && d.attribute("id") == Some(id) && d.attribute("kind") == Some("popoverPresentation"));
            let popovers: Vec<usize> = (0..scene.segues.len()).filter(|&i| is_popover(&scene.segues[i])).collect();
            if !popovers.is_empty() {
                if !scene.containers.is_empty() {
                    return fail("popover segues beside container views are not supported by this ibtool");
                }
                let mut placed: Vec<usize> = popovers.iter().rev().copied().collect();
                placed.extend((0..scene.segues.len()).filter(|i| !popovers.contains(i)));
                let new_index = |doc: usize| placed.iter().position(|&p| p == doc).expect("every segue is placed");
                let rename = |old: &str| -> String {
                    match old.strip_prefix("upstream segue ").and_then(|i| i.parse::<usize>().ok()) {
                        Some(doc) => format!("upstream segue {}", new_index(doc)),
                        None => old.to_string(),
                    }
                };
                for a in &mut scene.actions {
                    a.3 = rename(&a.3);
                }
                for o in &mut scene.view_outlets {
                    o.1 = rename(&o.1);
                }
                // Their anchor outlets in placeholder order too.
                scene.view_outlets.sort_by_key(|o| o.1.strip_prefix("upstream segue ").and_then(|i| i.parse::<usize>().ok()));
                scene.segues = placed.iter().map(|&doc| scene.segues[doc].clone()).collect();
                scene.segue_listing = Some((0..placed.len()).map(new_index).collect());
            }
            // A xib's recognizers are its nib's own top-level objects, after
            // its view (below), not placeholders.
            let xib_gestures = xib && !recognizers.is_empty();
            if xib_gestures && (!scene.segues.is_empty() || recognizers.iter().any(|r| gesture_delegate(*r) || gesture_segue(*r).is_some())) {
                return fail("a xib's gesture recognizers beside segues, or with outlets or segues of their own, are not supported by this ibtool");
            }
            let gesture_proxies: Vec<Value> = if xib_gestures {
                Vec::new()
            } else {
                numbered.iter().enumerate().map(|(i, g)| proxy(&mut nib, &format!("UpstreamPlaceholder-{}", gesture_base + i + 1), &format!("gesture {g}"))).collect()
            };
            // Where they go with the first responder last isn't established.
            if responder_last && (!gesture_proxies.is_empty() || !referenced.is_empty()) {
                return fail("gesture recognizers or custom objects in a xib whose first responder follows its view are not supported by this ibtool");
            }
            let lead = (if responder_last { 1 } else { 2 }) + gesture_base;
            top.splice(lead..lead, gesture_proxies);
            if !xib_gestures {
                objects.splice(lead..lead, numbered.iter().map(|g| reference(format!("gesture {g}"))));
            }
            let object_proxies: Vec<Value> =
                referenced.iter().enumerate().map(|(i, id)| proxy(&mut nib, &format!("UpstreamPlaceholder-{}", object_base + i + 1), &view_name(id))).collect();
            let at = lead + if xib_gestures { 0 } else { numbered.len() } + usize::from(controller_first);
            top.splice(at..at, object_proxies);
            objects.splice(at..at, referenced.iter().map(|id| reference(view_name(id))));
            for i in 0..scene.segues.len() {
                let n = i + 1 + gesture + usize::from(upstream_used);
                let name = format!("upstream segue {i}");
                top.push(proxy(&mut nib, &format!("UpstreamPlaceholder-{n}"), &name));
                objects.push(reference(name));
            }
            let mut guide_constraints = Vec::new();
            let guide_kinds: Vec<&'static str> = scene.guides.iter().map(|g| g.1).collect();
            for kind in guide_kinds {
                let (guide, names) = legacy_guide(&mut nib, &root_name, kind);
                subview_values.push(guide);
                guide_constraints.extend(names);
            }
            if !subview_values.is_empty() {
                values.push(("UISubviews", nib.array("NSMutableArray", subview_values)));
            }
            values.extend(deferred);
            if let Some(background) = background {
                values.push(("UIBackgroundColor", color(&mut nib, background)?));
            } else if scenekit {
                // A SceneKit view's is white unless the document gives one,
                // as an ARSCNView's (a corpus storyboard).
                values.push(("UIBackgroundColor", nib.system_color("whiteColor", &SystemColor::Gray([1.0, 1.0]))?));
            }
            values.push(("UIDeepDrawRect", Value::Bool(true)));
            if view.attribute("opaque").is_none() {
                values.push(("UIOpaque", Value::Bool(true)));
            }
            // Its tag and touch handling, as a subview's (four probes).
            hidden_and_tag(&mut values, view)?;
            if view.attribute("userInteractionEnabled").is_some() {
                values.push(("UIUserInteractionDisabled", Value::Bool(true)));
            }
            if view.attribute("multipleTouchEnabled").is_some() {
                values.push(("UIMultipleTouchEnabled", Value::Bool(true)));
            }
            // Not resizing its subviews, it leaves the key out (one probe).
            if view.attribute("autoresizesSubviews").is_none() {
                values.push(("UIAutoresizeSubviews", Value::Bool(true)));
            }
            if mask != 0 {
                values.push(("UIAutoresizingMask", Value::Int(mask)));
            }
            // A content mode other than scale to fill after the mask (two
            // probes), then clipping (one); beside clearing or a tint they
            // are refused.
            let mode = content_mode(view.attribute("contentMode").unwrap_or("scaleToFill"))?;
            let clips = view.attribute("clipsSubviews").is_some();
            if (mode != 0 || clips) && (view.attribute("clearsContextBeforeDrawing").is_some() || tint.is_some()) {
                return fail("a root view's content mode or clipping beside clearsContextBeforeDrawing or a tint colour is not supported by this ibtool");
            }
            if mode != 0 {
                values.push(("UIContentMode", Value::Int(mode)));
            }
            if clips {
                values.push(("UIClipsToBounds", Value::Bool(true)));
            }
            if view.attribute("clearsContextBeforeDrawing").is_some() {
                values.push(("UIClearsContextBeforeDrawing", Value::Bool(false)));
            }
            if let Some(tint) = tint {
                values.push(("UITintColor", color(&mut nib, tint)?));
            }

            // The view's constraints: the guides' first, then the document's in
            // the order Xcode gives them, by first attribute.
            let safe_area_id = safe_area.map(|g| attr(g, "id")).transpose()?;
            let mut known: Vec<&str> = vec![view_id];
            known.extend(view.descendants().filter(|d| d.is_element() && d.parent().is_some_and(|p| p.has_tag_name("subviews"))).filter_map(|d| d.attribute("id")));
            let item = |id: &str| -> Result<Value, String> {
                if let Some((_, kind)) = scene.guides.iter().find(|g| g.0 == id) {
                    return Ok(reference(format!("guide {kind}")));
                }
                if !known.contains(&id) {
                    return fail(format!("constraint item {id} is not supported by this ibtool"));
                }
                Ok(reference(view_name(id)))
            };
            // A group's place: its item's frame origin by distance from the
            // root view's, then x, then id; the safe-area guide's is the origin.
            let direct: Vec<Node> = children(view, "subviews").flat_map(|s| s.children().filter(|c| c.is_element())).collect();
            // The bottom legacy guide's is the root view's foot (three
            // probes).
            let bottom_guide = scene.guides.iter().find(|g| g.1 == "bottom").map(|g| g.0);
            let place = |id: &str| -> Result<(f64, f64), String> {
                if Some(id) == safe_area_id {
                    return Ok((0.0, 0.0));
                }
                if Some(id) == bottom_guide {
                    return Ok((f.h * f.h, 0.0));
                }
                if let Some(v) = direct.iter().find(|v| v.attribute("id") == Some(id)) {
                    let f = subview_frame(*v)?;
                    return Ok((f.x * f.x + f.y * f.y, f.x));
                }
                // A view nested in plain views: its origin in the root view's
                // coordinates (four probes; a label or text field as a plain
                // view, two; any other view as the leaf, its origin alone
                // counting: buttons, image, text and collection views, four
                // corpus files; plain views in stack and scroll views, their
                // document frames summed the same way, whatever the scroll
                // view's content, five).
                let nested = || format!("root view constraints on a view nested in other than plain views ({id}) are not supported by this ibtool");
                let leaf = view.descendants().find(|d| d.is_element() && d.attribute("id") == Some(id)).ok_or_else(nested)?;
                let mut v = leaf;
                let (mut x, mut y) = (0.0, 0.0);
                while v != view {
                    let kind = if v == leaf { true } else { ["view", "stackView", "scrollView"].iter().any(|t| v.has_tag_name(*t)) };
                    if !kind || v.parent().is_none_or(|p| !p.has_tag_name("subviews")) {
                        return fail(nested());
                    }
                    let parent = v.parent().and_then(|p| p.parent()).ok_or_else(nested)?;
                    // The root's subview where it is laid out, if that
                    // doesn't resize it and so move what it holds.
                    let f = if parent == view {
                        let (laid, document) = (subview_frame(v)?, frame(v)?);
                        if (laid.w, laid.h) != (document.w, document.h) {
                            return fail(nested());
                        }
                        laid
                    } else {
                        frame(v)?
                    };
                    (x, y) = (x + f.x, y + f.y);
                    v = parent;
                }
                Ok((x * x + y * y, x))
            };
            let mut xml_constraints: Vec<((f64, f64), (&str, u8, [usize; 4]), Node, &str, Option<&str>)> = Vec::new();
            for cs in children(view, "constraints") {
                for c in children(cs, "constraint") {
                    only_attributes(c, &[
            ("firstItem", None), ("firstAttribute", None), ("relation", None), ("secondItem", None), ("secondAttribute", None), ("multiplier", None),
            ("constant", None), ("symbolic", Some("YES")), ("priority", None), ("identifier", None), ("placeholder", Some("YES")), ("type", None), ("id", None),
        ])?;
                    if c.attribute("placeholder").is_some() {
                        continue;
                    }
                    let first = c.attribute("firstItem").unwrap_or(view_id);
                    let second = c.attribute("secondItem").unwrap_or(view_id);
                    if c.attribute("secondItem").is_none() && c.attribute("secondAttribute").is_none() {
                        return fail("a root view constraint without a second item is not supported by this ibtool");
                    }
                    if first == second {
                        // A subview's aspect ratio the root view holds is the
                        // subview's own (one probe).
                        if first != view_id && direct.iter().any(|v| v.attribute("id") == Some(first)) {
                            continue;
                        }
                        return fail("a constraint between an item and itself is not supported by this ibtool");
                    }
                    // Where a legacy guide's own constraints go isn't established;
                    // one as the second item of a sibling constraint is.
                    let legacy = |id: &str| scene.guides.iter().any(|g| g.0 == id);
                    let from_bottom_guide = Some(first) == bottom_guide && second != view_id && !legacy(second);
                    if (legacy(first) && !from_bottom_guide) || (legacy(second) && first == view_id) {
                        return fail("constraints from a legacy layout guide, or between one and the root view, are not supported by this ibtool");
                    }
                    for id in [first, second] {
                        if id != view_id && Some(id) != safe_area_id && !known.contains(&id) && !legacy(id) {
                            return fail(format!("constraints on {id} are not supported by this ibtool"));
                        }
                    }
                    let nested = (second != view_id && Some(second) != safe_area_id && !legacy(second) && !direct.iter().any(|v| v.attribute("id") == Some(second))).then(|| view_depth(view, second));
                    let mut key = constraint_key(view_id, first, attr(c, "firstAttribute")?, second, attr(c, "secondAttribute")?, nested)?;
                    // A deeper view's to the safe-area guide come before its
                    // own to the root view, a subview's after (50 random
                    // xibs and a corpus xib).
                    if Some(second) == safe_area_id && first != view_id && !direct.iter().any(|v| v.attribute("id") == Some(first)) {
                        key.1 = 0;
                    }
                    xml_constraints.push((place(key.0)?, key, c, first, Some(second)));
                }
            }
            xml_constraints.sort_by(|a, b| a.0 .0.total_cmp(&b.0 .0).then(a.0 .1.total_cmp(&b.0 .1)).then(constraint_order(&a.1, &b.1)));
            // Xcode compares two views nested in one of the root's subviews
            // by their places in the nearest view holding both, others by
            // their places in the root view, which needn't be an order (13
            // probes): where the two disagree, refused.
            let node = |id: &str| view.descendants().find(|d| d.is_element() && d.attribute("id") == Some(id));
            for (i, a) in xml_constraints.iter().enumerate() {
                for b in &xml_constraints[i + 1..] {
                    let (Some(na), Some(nb)) = (node(a.1 .0), node(b.1 .0)) else { continue };
                    let Some(common) = na.ancestors().find(|v| v.children().any(|c| c.has_tag_name("subviews")) && nb.ancestors().any(|w| w == *v)) else { continue };
                    if common == view {
                        continue;
                    }
                    let local = |n: Node| -> Result<(f64, f64), String> {
                        let (mut x, mut y) = (0.0, 0.0);
                        for v in n.ancestors().take_while(|v| *v != common).filter(|v| v.parent().is_some_and(|p| p.has_tag_name("subviews"))) {
                            let f = frame(v)?;
                            (x, y) = (x + f.x, y + f.y);
                        }
                        Ok((x * x + y * y, x))
                    };
                    let (la, lb) = (local(na)?, local(nb)?);
                    let by_local = la.0.total_cmp(&lb.0).then(la.1.total_cmp(&lb.1));
                    let by_root = a.0 .0.total_cmp(&b.0 .0).then(a.0 .1.total_cmp(&b.0 .1));
                    if by_local != by_root {
                        return fail("root view constraints on two views in one subview, whose places in it and in the root view disagree, are not supported by this ibtool");
                    }
                }
            }
            // The guides as their ties measure them (docs/clean-room/ibtool.md),
            // at the root's frame in the document, where it is laid out at
            // another size too (a corpus storyboard at iOS 12 and 16).
            let mut tie_guides: Vec<(&str, Frame)> = safe_area_id.map(|id| (id, Frame { x: 0.0, y: 0.0, w: 0.0, h: 0.0 })).into_iter().collect();
            for (id, kind) in &scene.guides {
                let y = if *kind == "bottom" { document.h } else { 0.0 };
                tie_guides.push((id, Frame { x: 0.0, y, w: document.w, h: if *kind == "bottom" { 0.0 } else { 1.0 } }));
            }
            order_ties(&mut xml_constraints, |o| (o.1, o.2), &direct, &tie_guides)?;
            // Views deeper than the root's subviews that its constraints name,
            // in their order: the objects list them after the root's
            // subviews, not under their own superviews (six probes).
            let root_withheld = device_withheld(&nib, view, &excluded_constraints(view)?)?;
            for (_, _, c, first, second) in &xml_constraints {
                for id in std::iter::once(*first).chain(*second) {
                    let name = view_name(id);
                    let nested = scene.subviews.iter().any(|s| s.1 == name && s.0.is_some());
                    if !nested {
                        continue;
                    }
                    let excluded = if c.attribute("id").is_some_and(|c| root_withheld.contains(&c)) { Some(constraint_name(*c)?) } else { None };
                    match scene.held_pulled.iter_mut().find(|p| p.holder == root_name && p.view == name) {
                        Some(p) if excluded.is_none() => p.excluded = None,
                        Some(_) => {}
                        None => scene.held_pulled.push(Pulled { holder: root_name.clone(), view: name, excluded }),
                    }
                }
            }
            let mut constraint_values: Vec<Value> = guide_constraints.iter().map(|n| reference(n.clone())).collect();
            // Those relating subviews its default variation leaves out come
            // first (two probes); one of them installed by default isn't
            // established (a probe: Xcode leaves it out too).
            let hidden = default_excluded_subviews(view)?;
            if !hidden.is_empty() {
                let excluded_ids = excluded_constraints(view)?;
                let on_hidden = |first: &str, second: Option<&str>| hidden.contains(&first) || second.is_some_and(|s| hidden.contains(&s));
                for (_, _, c, first, second) in &xml_constraints {
                    if on_hidden(first, *second) && !excluded_ids.contains(&attr(*c, "id")?) {
                        return fail("a constraint installed on a subview the default variation leaves out is not supported by this ibtool");
                    }
                }
                // Their order among themselves is established for one each with
                // the root view (four probes); with more, or between such
                // subviews, Xcode's isn't the installed views' nor any order of
                // their places, attributes and ids found (40 random probes), so
                // this ibtool keeps that order, the rest of the nib exact.
                xml_constraints.sort_by_key(|(_, _, _, first, second)| !on_hidden(first, *second));
            }
            let mut constraint_names = Vec::new();
            let excluded = excluded_constraints(view)?;
            let withheld_ids = device_withheld(&nib, view, &excluded)?;
            let mut candidates = Vec::new();
            // The safe-area guide is archived where an installed constraint
            // first uses it, else in the view's guides (one probe).
            let (mut safe_area_used, mut safe_area_defined) = (false, false);
            for (_, _, c, first, second) in &xml_constraints {
                let withheld = withheld_ids.contains(&attr(*c, "id")?);
                let mut items = Vec::new();
                let mut names = Vec::new();
                for id in std::iter::once(*first).chain(*second) {
                    if Some(id) != safe_area_id {
                        items.push(item(id)?);
                        // A legacy guide is itself in the objects (four
                        // probes); its own constraints aren't candidates.
                        names.push(match scene.guides.iter().find(|g| g.0 == id) {
                            Some((_, kind)) => format!("guide {kind}"),
                            None => view_name(id),
                        });
                        continue;
                    }
                    safe_area_used = true;
                    names.push("safe area".to_string());
                    if safe_area_defined || withheld {
                        items.push(reference("safe area guide"));
                    } else {
                        safe_area_defined = true;
                        items.push(safe_area_guide(&mut nib, &root_name));
                    }
                }
                let second = (items.len() == 2).then(|| items.pop()).flatten();
                let first = items.pop().expect("a first item");
                let name = constraint_name(*c)?;
                constraint_names.push(name.clone());
                candidates.push((*c, name.clone(), names));
                let Value::New(o) = document_constraint(&mut nib, *c, first, second)? else { unreachable!() };
                if withheld {
                    nib.withheld.push(o.named(name));
                } else {
                    constraint_values.push(Value::New(o.named(name)));
                }
            }
            record_variation(&mut nib, view, &root_name, &excluded, candidates)?;
            if !constraint_values.is_empty() {
                values.push(("UIViewAutolayoutConstraints", nib.array("NSMutableArray", constraint_values)));
            }
            if safe_area_used {
                let guide = if safe_area_defined { reference("safe area guide") } else { safe_area_guide(&mut nib, &root_name) };
                values.push(("UIViewLayoutGuides", nib.array("NSMutableArray", vec![guide])));
            }
            margins(&mut values, view)?;
            restoration_identifier(&mut nib, &mut values, view);
            values.push(("UIViewSemanticContentAttribute", Value::Int(0)));
            nib.large_content(&mut values);
            // A reusable view's identifier, even empty, after the large
            // content (three probes).
            let root_class = match view.tag_name().name() {
                "collectionReusableView" => "UICollectionReusableView",
                "sceneKitView" => "SCNView",
                "arscnView" => "ARSCNView",
                "scrollView" => "UIScrollView",
                _ => "UIView",
            };
            if view.has_tag_name("scrollView") {
                scroll_values(&mut values, view)?;
            }
            // A SceneKit view's own keys follow, its `backgroundColor` the
            // view's background or nil (two corpus storyboards, as an
            // ARSCNView's).
            if scenekit {
                let shared = match child(view, "color", "backgroundColor") {
                    Some(background) => color(&mut nib, background)?,
                    None => Value::Nil,
                };
                if !matches!(shared, Value::Ref(_) | Value::Nil) {
                    return fail("a root SceneKit view's background not shared with its view's is not supported by this ibtool");
                }
                values.extend([
                    ("loops", Value::Bool(true)),
                    ("playing", Value::Bool(false)),
                    ("autoenablesDefaultLighting", Value::Bool(false)),
                    ("jitteringEnabled", Value::Bool(false)),
                    ("temporalAntialiasingEnabled", Value::Bool(false)),
                    ("allowsCameraControl", Value::Bool(false)),
                    ("backgroundColor", shared),
                    ("ibSceneName", Value::Nil),
                    ("ibWantsMultisampling", Value::Bool(false)),
                    ("ibPreferredRenderingAPI", Value::Int(0)),
                ]);
            }
            if let Some(reuse) = view.attribute("reuseIdentifier") {
                if root_class == "UIView" {
                    return fail("the reuseIdentifier attribute of <view> is not supported by this ibtool");
                }
                values.push(("UIReuseIdentifier", nib.string(reuse)));
            }
            // A custom class is swapped in for the root view when it loads.
            let root_object = if view.attribute("customClass").is_some() {
                let class = runtime_class_name(view, module, root_class)?;
                values.push(("UIClassName", nib.string(&class)));
                values.push(("UIOriginalClassName", nib.string(root_class)));
                Object::new("UIClassSwapper", values)
            } else {
                Object::new(root_class, values)
            };
            top.push(Value::New(root_object.named(root_name.clone())));

            objects.push(reference(root_name.clone()));
            if let Some(responder) = responder.take() {
                top.push(responder);
                objects.push(reference("responder"));
            }
            // A xib's recognizers, top-level after its view in document
            // order and listed right after it, their actions on the owner by
            // selector (a corpus xib's three).
            let mut xib_gesture_actions: Vec<(String, String)> = Vec::new();
            if xib_gestures {
                for r in &recognizers {
                    let id = attr(*r, "id")?;
                    let (object, selectors) = gesture_recognizer(&mut nib, module, *r, vc_id)?;
                    top.push(Value::New(object.named(format!("gesture {id}"))));
                    objects.push(reference(format!("gesture {id}")));
                    xib_gesture_actions.extend(selectors.into_iter().map(|s| (s, format!("gesture {id}"))));
                }
                xib_gesture_actions.sort_by(|a, b| a.0.cmp(&b.0));
            }
            // The safe-area guide follows the root view.
            let placeholder = |nib: &mut Nib| {
                let identifier = nib.string("");
                Object::new("UILayoutGuide", vec![
                    ("UILayoutGuideOwningView", Value::Nil),
                    ("UILayoutGuideIdentifier", identifier),
                    ("UILayoutGuideOwningViewIsLocked", Value::Bool(false)),
                    ("UILayoutGuideShouldBeArchived", Value::Bool(false)),
                    ("UILayoutGuideAllowsNegativeDimensions", Value::Bool(false)),
                ])
            };
            if has_safe_area {
                objects.push(Value::New(placeholder(&mut nib).named("safe area")));
            }
            objects.extend(constraint_names.iter().map(|n| reference(n.clone())));
            objects.extend(scene.guides.iter().map(|g| reference(format!("guide {}", g.1))));
            // A xib's cells and views beside its view: top-level after it in
            // document order (the first responder in its place).
            let mut roots: Vec<(String, Value)> = Vec::new();
            // Their turns after the view's among the objects: a cell's lists
            // its content view, its guide and the content's subviews, each
            // given here; another view's is a view's, its guide first.
            let mut root_turns: Vec<(String, Option<(String, Vec<Value>)>, bool)> = Vec::new();
            // Their own names, for outlets to them.
            let mut outside: Vec<String> = Vec::new();
            if xib && !extra_roots.is_empty() {
                if is_list || !scene.gestures.is_empty() || !referenced.is_empty() {
                    return fail("cells or views beside a xib's table, collection view, gesture recognizers or custom objects are not supported by this ibtool");
                }
                for r in &extra_roots {
                    // A custom object: its class swapped in for
                    // UICustomObject, listing nothing, its outlets sorted
                    // with the others (one probe).
                    if r.has_tag_name("customObject") {
                        only_attributes(*r, &[("id", None), ("customClass", None), ("customModule", None), ("customModuleProvider", None)])?;
                        only_children(*r, &["connections"])?;
                        let name = view_name(attr(*r, "id")?);
                        let class = runtime_class_name(*r, module, "UICustomObject")?;
                        let values = vec![("UIClassName", nib.string(&class)), ("UIOriginalClassName", nib.string("UICustomObject"))];
                        view_connections(&mut scene, *r, &name)?;
                        outside.push(name.clone());
                        roots.push((name.clone(), Value::New(Object::new("UIClassSwapper", values).named(name))));
                        continue;
                    }
                    let guide = layout.is_some_and(|l| l.cell_guides.iter().any(|g| Some(g.as_str()) == r.attribute("id")));
                    if r.has_tag_name("tableViewCell") {
                        let cell = table::xib_cell(&mut nib, module, *r, guide, vc_id)?;
                        scene.control_outlets.extend(cell.control_outlets);
                        scene.view_outlets.extend(cell.outlets);
                        scene.own_constraints.extend(cell.own_constraints);
                        scene.held_pulled.extend(cell.held_pulled);
                        scene.actions.extend(cell.actions);
                        scene.subviews.extend(cell.subviews);
                        outside.extend([cell.name.clone(), cell.content.clone()]);
                        root_turns.push((cell.name.clone(), Some((cell.content, cell.first)), false));
                        roots.push((cell.name, cell.value));
                        continue;
                    }
                    // Another view, compiled as a plain subview is, its
                    // constraints those its subviews are on.
                    scene.constrained.extend(constrained_views(*r));
                    let saved = scene.parent.take();
                    let value = match frame_node(*r) {
                        Some(_) => placed_subview(&mut nib, &mut scene, *r, xib_frame(*r)?)?,
                        None => subview(&mut nib, &mut scene, *r)?,
                    };
                    scene.parent = saved;
                    let name = view_name(attr(*r, "id")?);
                    outside.push(name.clone());
                    // Its safe-area guide, unowned, after a collection
                    // view's layout (one probe each).
                    root_turns.push((name.clone(), None, guide));
                    roots.push((name, value));
                }
            }
            // Then breadth first: each view in turn, from a queue, lists the
            // constraints it holds and then its subviews, which join the queue.
            // Its constraints take a turn of their own, between them and its
            // subviews, listing the views they name deeper than its subviews
            // that aren't listed yet, in their order: right before the turn of
            // the holder's first subview (twenty probes, two holders side by
            // side among them, and four corpus storyboards). The views and
            // cells beside a xib's view take their turns after the view's, in
            // the same queue; a cell's lists its content view and the
            // content's subviews, the content view's turn before theirs (150
            // random xibs).
            let held_pulled = std::mem::take(&mut scene.held_pulled);
            let mut lifted: Vec<&Pulled> = Vec::new();
            // (view, whether it is the turn of the view's constraints)
            let mut queue: std::collections::VecDeque<(Option<&String>, bool)> = [(None, false)].into();
            queue.extend(root_turns.iter().map(|r| (Some(&r.0), false)));
            // The views in the objects' order: the root, then breadth first.
            let mut order = vec![root_name.clone()];
            while let Some((v, held)) = queue.pop_front() {
                if held {
                    for p in pulled_by(&held_pulled, v.unwrap_or(&root_name)) {
                        let view = &p.view;
                        if !order.contains(view) {
                            lifted.push(p);
                            objects.push(reference(view.clone()));
                            order.push(view.clone());
                            queue.push_back((Some(view), false));
                        }
                    }
                    continue;
                }
                let beside = v.and_then(|v| root_turns.iter().find(|r| &r.0 == v));
                if let Some((_, Some((content, first)), _)) = beside {
                    objects.extend(first.iter().map(|o| match o {
                        Value::Ref(r) => reference(r.clone()),
                        _ => table::cell_safe_area(&mut nib),
                    }));
                    queue.push_back((Some(content), false));
                    for (_, s) in scene.subviews.iter().filter(|s| s.0.as_ref() == Some(content)) {
                        order.push(s.clone());
                        queue.push_back((Some(s), false));
                    }
                    continue;
                }
                if v.is_none() {
                    queue.push_back((None, true));
                }
                let subviews_first = v.is_some_and(|v| scene.effect_contents.contains(v));
                let constraints = |v: &String| scene.own_constraints.iter().filter(|c| &c.0 == v).map(|c| reference(c.1.clone())).collect::<Vec<_>>();
                // A subview's own safe-area guide (or a scroll view's guides)
                // comes first in its turn.
                for _ in scene.unused_guides.iter().filter(|g| Some(*g) == v) {
                    if subviews_first {
                        return fail("a visual effect view's safe-area guide is not supported by this ibtool");
                    }
                    objects.push(Value::New(placeholder(&mut nib)));
                }
                // A collection view's layout comes before its constraints
                // (three probes).
                let layout_child = v.map(|v| format!("{v} layout")).filter(|l| scene.subviews.iter().any(|s| s.0.as_ref() == v && s.1 == *l));
                if let Some(l) = &layout_child {
                    let s = &scene.subviews.iter().find(|s| s.1 == *l).expect("found above").1;
                    objects.push(reference(s.clone()));
                    order.push(s.clone());
                    queue.push_back((Some(s), false));
                }
                if beside.is_some_and(|r| r.2) {
                    objects.push(table::cell_safe_area(&mut nib));
                }
                let held_turn = v.filter(|v| held_pulled.iter().any(|p| &p.holder == *v));
                if let Some(v) = v.filter(|_| !subviews_first) {
                    objects.extend(constraints(v));
                    if let Some(h) = held_turn {
                        queue.push_back((Some(h), true));
                    }
                }
                if let Some((_, items)) = v.and_then(|v| scene.toolbar_items.iter().find(|t| &t.0 == v)) {
                    objects.extend(items.iter().map(|i| reference(i.clone())));
                    queue.extend(items.iter().map(|i| (Some(i), false)));
                }
                if let Some((_, view)) = v.and_then(|v| scene.item_views.iter().find(|t| &t.0 == v)) {
                    objects.push(reference(view.clone()));
                }
                let inlined = v.is_some_and(|v| scene.effect_content_views.contains(v));
                let fresh: Vec<&String> = scene.subviews.iter().filter(|s| s.0.as_ref() == v && !inlined && !outside.contains(&s.1) && !order.contains(&s.1) && Some(&s.1) != layout_child.as_ref()).map(|s| &s.1).collect();
                for s in fresh {
                    objects.push(reference(s.clone()));
                    order.push(s.clone());
                    queue.push_back((Some(s), false));
                    // A visual effect view's content view's subviews follow
                    // it, before the effect view's own constraints (a
                    // corpus storyboard; a probe of one with the content's
                    // constraints fits either way).
                    if scene.effect_content_views.contains(s) {
                        for (_, c) in scene.subviews.iter().filter(|c| c.0.as_ref() == Some(s)) {
                            objects.push(reference(c.clone()));
                            order.push(c.clone());
                            queue.push_back((Some(c), false));
                        }
                    }
                }
                if let Some(v) = v.filter(|_| subviews_first) {
                    objects.extend(constraints(v));
                    if held_turn.is_some() {
                        return fail("a visual effect view's constraints on views deeper than its subviews are not supported by this ibtool");
                    }
                }
            }
            scene.subviews.extend(outside.into_iter().map(|n| (None, n)));
            if !roots.is_empty() {
                let root_top = top.iter().position(|v| matches!(v, Value::New(o) if o.name.as_deref() == Some(root_name.as_str()))).ok_or("the xib's view among the nib's top-level objects")?;
                let root_obj = objects.iter().position(|v| matches!(v, Value::Ref(r) if *r == root_name)).ok_or("the xib's view among the nib's objects")?;
                if responder_at > roots.len() {
                    return fail("a xib's first responder after its other top-level objects is not supported by this ibtool");
                }
                let mut responder_top = if responder_last { Some(top.remove(root_top + 1)) } else { None };
                if responder_last {
                    objects.remove(root_obj + 1);
                }
                let mut top_after = Vec::new();
                let mut objects_after = Vec::new();
                for (i, (name, value)) in roots.into_iter().enumerate() {
                    if responder_last && i + 1 == responder_at {
                        top_after.extend(responder_top.take());
                        objects_after.push(reference("responder"));
                    }
                    top_after.push(value);
                    objects_after.push(reference(name));
                }
                if let Some(r) = responder_top.take() {
                    top_after.push(r);
                    objects_after.push(reference("responder"));
                }
                top.splice(root_top + 1..root_top + 1, top_after);
                objects.splice(root_obj + 1..root_obj + 1, objects_after);
            }
            // The placeholder view of a lone view, or of an empty xib, leaves
            // the nib; nothing else refers to it.
            if layout.is_some_and(|l| l.placeholder) {
                top.retain(|v| !matches!(v, Value::New(o) if o.name.as_deref() == Some(root_name.as_str())));
                objects.retain(|v| !matches!(v, Value::Ref(r) if *r == root_name));
            }
            if layout.is_some_and(|l| l.in_controller) {
                let at = top.iter().position(|v| matches!(v, Value::New(o) if o.name.as_deref() == Some(root_name.as_str()))).ok_or("a xib's controller's view")?;
                let view_object = std::mem::replace(&mut top[at], Value::Nil);
                top[at] = Value::New(Object::new("UIViewController", vec![("UIView", view_object)]).named("xib controller".to_string()));
                let listed = objects.iter().position(|v| matches!(v, Value::Ref(r) if *r == root_name)).ok_or("a xib's controller's view")?;
                objects.insert(listed, reference("xib controller"));
            }
            // Runtime attributes and accessibility configurations go in that
            // order too, each view's as the document gives them (eight
            // probes, and six of accessibility on several views). Key-value
            // pairs of several views (runtime attributes and switches'
            // frames) go by their views' places in the objects list,
            // counted from 1, compared as decimal strings: 10 to 19 before
            // 2 (436 probes of 2 to 30 views, before and after other
            // objects and proxies, and a corpus storyboard's three switches).
            let listed = |name: &String| objects.iter().position(|o| matches!(o, Value::Ref(r) if r == name)).map(|i| (i + 1).to_string());
            for (view, _) in &scene.pairs {
                if listed(view).is_none() {
                    return fail("key-value pairs of a view the objects don't list are not supported by this ibtool");
                }
            }
            scene.pairs.sort_by_key(|p| listed(&p.0));
            // The order Xcode visits the views, which orders actions with
            // one selector and same-class views' outlets of one name: a
            // storyboard's root view's subviews in document order, then,
            // from the last visited, each one's own the same way (a stack);
            // a xib's in document order, each view before its subviews
            // (three probes, containers nested and not).
            let visit = visited_views(view, xib, false)?;
            // Accessibility configurations go in that order too, the root
            // view's first (twelve probes and corpus storyboards, and nine
            // of views constraints pull up the objects list, whose order
            // that list doesn't give).
            let visited_at = |name: &String| if *name == root_name { Some(0) } else { visit.iter().position(|v| v == name).map(|i| i + 1) };
            scene.accessibility.sort_by_key(|a| visited_at(&a.0).unwrap_or(usize::MAX));

            // Outlets, `view` among them, then actions, each in byte order of
            // their names.
            let mut connections = Vec::new();
            // A xib's `view` outlet is the owner's own, among the others;
            // a storyboard's comes before the controller's outlets, an
            // explicit `view` among them (a corpus storyboard).
            let mut outlets: Vec<(&str, &str, &str)> = Vec::new();
            if !xib {
                outlets.push(("view", "owner", &root_name));
            }
            outlets.extend(vc_outlets.iter().map(|(l, d)| (l.as_str(), "upstream", d.as_str())));
            outlets.extend(scene.containers.iter().map(|(p, v)| ("containerView", p.as_str(), v.as_str())));
            outlets.extend(scene.control_outlets.iter().map(|(l, v, d)| (l.as_str(), v.as_str(), d.as_str())));
            for (label, source, destination) in &scene.view_outlets {
                let constraint = constraint_names.contains(destination) || scene.own_constraints.iter().any(|c| c.1 == *destination);
                if *destination != root_name && !constraint && !scene.subviews.iter().any(|s| s.1 == *destination) && !referenced.iter().any(|id| view_name(id) == *destination) {
                    return fail("a view's outlets to anything but the controller and its views are not supported by this ibtool");
                }
                outlets.push((label, source, destination));
            }
            // Those of one name from views by the views' UIKit classes,
            // whatever their custom classes: a picker's before a text
            // field's, a text field's before a text view's (five probes).
            let class_of = |source: &str| {
                let id = source.strip_prefix("view ")?;
                let v = view.document().descendants().find(|d| d.is_element() && d.attribute("id") == Some(id))?;
                Some(uikit_class(v.tag_name().name()))
            };
            // Then, between views of one class, in the order Xcode visits
            // them, as actions with one selector (two of the corpus's).
            let visit_of = |source: &str| visit.iter().position(|v| v == source);
            // A container's segue placeholder's outlet and the controller's
            // own of that name come in either order (a corpus storyboard
            // each), by what isn't established.
            if !scene.containers.is_empty() && vc_outlets.iter().any(|(l, _)| l == "containerView") {
                return fail("a controller's own containerView outlet beside a container view's embed segue is not supported by this ibtool");
            }
            outlets.sort_by_cached_key(|o| (o.0, class_of(o.1).unwrap_or_default(), visit_of(o.1)));
            // A view's gesture recognizers are an outlet collection, before
            // the outlets.
            // The root view's first, as the objects list it (one probe).
            let mut gesture_sources: Vec<&str> = scene.gesture_views.iter().map(|(v, _)| v.as_str()).collect();
            gesture_sources.sort_by_key(|v| *v != root_name);
            outlets.splice(0..0, gesture_sources.into_iter().map(|v| ("gestureRecognizers", v, "")));
            // The controller's outlet collections, before its outlets.
            for (label, class, views) in &vc_collections {
                // Several constraints' order varies from run to run in Xcode
                // (a hash table's order: a corpus storyboard's two runs);
                // this ibtool keeps the document's.
                let is_constraint = |v: &String| constraint_names.contains(v) || scene.own_constraints.iter().any(|c| c.1 == *v);
                for v in views {
                    let constraint = is_constraint(v);
                    if *v != root_name && !constraint && !scene.subviews.iter().any(|s| s.1 == *v) {
                        return fail("an outlet collection of anything but the controller's views and constraints is not supported by this ibtool");
                    }
                }
                let views = views.iter().map(|v| reference(v.clone())).collect();
                connections.push(outlet_collection(&mut nib, label, "upstream", views, class, false));
            }
            // Views' own collections, in their document order, before the
            // outlets (a corpus xib); beside the controller's or the
            // recognizers', their order isn't established.
            if !scene.view_collections.is_empty() && (!vc_collections.is_empty() || !scene.gesture_views.is_empty()) {
                return fail("views' outlet collections beside the controller's or gesture recognizers' are not supported by this ibtool");
            }
            for (label, source, class, destinations) in std::mem::take(&mut scene.view_collections) {
                let is_constraint = |v: &String| constraint_names.contains(v) || scene.own_constraints.iter().any(|c| c.1 == *v);
                if destinations.len() > 1 && destinations.iter().any(is_constraint) {
                    return fail("an outlet collection of several constraints is not supported by this ibtool");
                }
                for d in &destinations {
                    if *d != root_name && !is_constraint(d) && !scene.subviews.iter().any(|s| s.1 == *d) {
                        return fail("an outlet collection of anything but the nib's views and constraints is not supported by this ibtool");
                    }
                }
                let destinations = destinations.into_iter().map(reference).collect();
                connections.push(outlet_collection(&mut nib, &label, &source, destinations, &class, false));
            }
            for (label, source, destination) in outlets {
                if label == "gestureRecognizers" {
                    let gestures = &scene.gesture_views.iter().find(|(v, _)| v == source).expect("listed above").1;
                    let gestures = gestures.iter().map(|g| reference(format!("gesture {g}"))).collect();
                    connections.push(outlet_collection(&mut nib, label, source, gestures, "NSArray", true));
                } else {
                    connections.push(outlet(&mut nib, label, source, destination));
                }
            }
            // By event, then selector; those with one selector in the order
            // Xcode visits their controls (above).
            let visited = |name: &String| visit.iter().position(|v| v == name);
            for (i, a) in scene.actions.iter().enumerate() {
                if scene.actions[..i].iter().any(|b| (b.2, &b.0) == (a.2, &a.0)) && scene.actions[..=i].iter().any(|b| (b.2, &b.0) == (a.2, &a.0) && visited(&b.1).is_none()) {
                    return fail("actions with one selector from controls outside the root view are not supported by this ibtool");
                }
            }
            // Of one selector a button's come before a plain view's of a custom class (four documents of our own).
            scene.actions.sort_by_cached_key(|a| (a.2, a.0.clone(), class_of(&a.1).unwrap_or_default(), visited(&a.1)));
            if !xib_gesture_actions.is_empty() && !scene.actions.is_empty() {
                return fail("a xib's gesture recognizers' actions beside its controls' are not supported by this ibtool");
            }
            for (selector, source) in &xib_gesture_actions {
                let values = vec![("UILabel", nib.string(selector)), ("UISource", reference(source.clone())), ("UIDestination", reference("upstream"))];
                connections.push(Value::New(Object::new("UIRuntimeEventConnection", values)));
            }
            for (selector, source, mask, destination) in &scene.actions {
                let label = nib.string(selector);
                let mut values = vec![("UILabel", label), ("UISource", reference(source.clone())), ("UIDestination", reference(destination.clone()))];
                // A bar button item's action has no mask.
                if *mask != 0 {
                    values.push(("UIEventMask", Value::Int(*mask)));
                }
                connections.push(Value::New(Object::new("UIRuntimeEventConnection", values)));
            }
            let pairs = std::mem::take(&mut scene.pairs).into_iter().map(|p| p.1).collect();
            let accessibility = std::mem::take(&mut scene.accessibility).into_iter().map(|a| a.1).collect();
            let holder = |name: &String| -> Option<String> {
                if constraint_names.contains(name) {
                    return Some(root_name.clone());
                }
                scene.own_constraints.iter().find(|c| &c.1 == name).map(|c| c.0.clone())
            };
            let lists = encode_variations(&mut nib, &mut objects, &lifted, holder, &root_name, view)?;
            // An ARSCNView comes before the placeholders, top-level and in
            // the objects (a corpus storyboard, and as a SceneKit view it
            // doesn't: a probe).
            let (mut top, mut objects) = (top, objects);
            if view.has_tag_name("arscnView") {
                let at = top.iter().position(|v| matches!(v, Value::New(o) if o.name.as_deref() == Some(root_name.as_str()))).ok_or("the root view among the top-level objects")?;
                let v = top.remove(at);
                top.insert(0, v);
                let at = objects.iter().position(|v| matches!(v, Value::Ref(r) if *r == root_name)).ok_or("the root view among the objects")?;
                let v = objects.remove(at);
                objects.insert(0, v);
            }
            let mut root = root_object_full(&mut nib, top, objects, connections, accessibility, pairs);
            if xib {
                rename_references(&mut root, "upstream", "owner");
            }
            // A pre-iOS 8 xib's runtime nib has its idiom's variation alone.
            if !lists.is_empty() && !idiom.is_some_and(|i| i.runtime) {
                let lists = nib.array("NSArray", lists);
                root.values.iter_mut().find(|v| v.0 == "UINibTraitStorageListsKey").expect("a root object's").1 = lists;
            }
            (root, upstream_used)
        };
        varied.append(&mut nib.varied);

        // The view controller's nib: the scene's placeholders and a class
        // swapper standing in for the controller, which loads the view nib.
        if let Some(identifier) = vc.attribute("storyboardIdentifier") {
            // Xcode can't write a name with a slash, and writes a non-ASCII
            // one decomposed.
            if identifier.is_empty() || identifier.contains('/') || !identifier.is_ascii() {
                return fail(format!("storyboard identifier {identifier:?} is not supported by this ibtool"));
            }
        }
        // A controller with a storyboard identifier is loaded by it.
        let vc_nib_name = vc.attribute("storyboardIdentifier").map_or_else(|| format!("{original_class}-{vc_id}"), str::to_string);
        let view_nib_name = format!("{vc_id}-view-{view_id}");
        // A scene is loaded when it is initial or identified, when a segue
        // leads to it, or when a navigation controller embeds it; it is
        // swapped in for its class only when initial, identified or of a
        // custom class.
        let is_initial = initial == Some(vc_id);
        let identified = vc.attribute("storyboardIdentifier").is_some();
        let segue_destination = reached.contains(vc_id);
        let embedded = navs.iter().any(|n| n.2 == vc_id && n.3) || held_children.contains(vc_id) || in_held_nav(vc_id);
        let embedded_here = embedded;
        // A parent's nib numbers an embedded controller's recognizers from 1
        // (`embedded_controller`): beside collections it isn't established.
        if embedded && collections_first {
            return fail("an embedded controller's outlet collections beside gesture recognizers are not supported by this ibtool");
        }
        let swapped = is_initial || identified || vc.attribute("customClass").is_some();
        let view_segues = listed_segues(&scene, vc);

        let mut vnib = Nib::new(settings);
        let owner = proxy(&mut vnib, "IBFilesOwner", "owner");
        let responder = proxy(&mut vnib, "IBFirstResponder", "responder");
        let storyboard = proxy(&mut vnib, "UIStoryboardPlaceholder", "storyboard");
        let mut swapper = Vec::new();
        if let Some(title) = vc.attribute("title") {
            swapper.push(("UITitle", vnib.text(vc_id, "title", title)));
        }
        // Its tab bar item, the document's, comes before its navigation item.
        let has_tab_item = child(vc, "tabBarItem", "tabBarItem").is_some();
        if has_tab_item {
            swapper.push(("UITabBarItem", tab::tab_bar_item(&mut vnib, vc, "tab bar item")?.0));
        }
        let mut bar_items = Vec::new();
        let mut bar_actions = Vec::new();
        let mut bar_segues = Vec::new();
        let mut bar_responder = Vec::new();
        let mut item_ids = Vec::new();
        let mut item_pairs = Vec::new();
        if let Some(item) = child(vc, "navigationItem", "navigationItem") {
            let parts = navigation_item_with(&mut vnib, item, "navigation item", vc_id, first_responder(vc))?;
            if !parts.title_parts.is_empty() {
                return fail("a controller's title view with subviews or constraints is not supported by this ibtool");
            }
            swapper.push(("UINavigationItem", parts.value));
            bar_items = parts.bar_items;
            bar_actions = parts.actions;
            bar_segues = parts.segues;
            bar_responder = parts.responder_actions;
            item_ids = parts.item_ids;
            item_pairs = parts.pairs;
            // In its own nib the objects list the navigation item, the tab
            // bar item, then the bar button items (a corpus storyboard's
            // two); a tab's child held by its parent alone has none (one
            // probe).
        }
        // A recognizer's segue is templated as a bar button item's is, after
        // the controls' (three probes); several, or beside bar button items'
        // segues, are refused.
        let gesture_segues: Vec<(Node, String)> =
            recognizers.iter().filter_map(|r| gesture_segue(*r).map(|sg| (sg, format!("gesture {}", r.attribute("id").unwrap_or_default())))).collect();
        if gesture_segues.len() > 1 || (!gesture_segues.is_empty() && !bar_segues.is_empty()) {
            return fail("several gesture recognizers' segues, or one beside bar button items' segues, are not supported by this ibtool");
        }
        bar_segues.extend(gesture_segues);
        let mut templates = segue::templates(&mut vnib, module, "controller", upstream_used, controller_placeholder, &view_segues, &own_segues, &bar_segues, &nib_names)?;
        let gesture_performs: Vec<(String, String)> = templates.performs.iter().filter(|p| p.0.starts_with("gesture ")).cloned().collect();
        templates.performs.retain(|p| !p.0.starts_with("gesture "));
        let mut external = templates.external;
        // The recognizers: the nib's objects in `gesture_listing`'s order,
        // kept alive in document order, mapped to their placeholders.
        // A navigation controller's root that nothing loads on its own has
        // them in the navigation controller's nib (two probes).
        let nav_root_only = navs.iter().any(|n| n.2 == vc_id && n.3) && !held_children.contains(vc_id) && !in_held_nav(vc_id);
        if !recognizers.is_empty() {
            // A tab or split view controller's child nothing else loads has
            // them in its parent's nib (a corpus storyboard).
            let child_only = held_children.contains(vc_id) && !in_held_nav(vc_id) && !is_initial && !identified && !segue_destination;
            // An identified one's too (a corpus storyboard's collection
            // view controller).
            let identified_root = nav_root_only && is_collection && identified && !is_initial && !segue_destination;
            if embedded_here && !(nav_root_only && !is_initial && !identified && !segue_destination) && !child_only && !identified_root {
                return fail("a gesture recognizer in an embedded controller's scene is not supported by this ibtool");
            }
        }
        // A view whose collection names its recognizers in another order
        // than the document's has them defined otherwise (one probe), not
        // established beside other views' (seven).
        let position = |id: &String| recognizers.iter().position(|r| r.attribute("id") == Some(id.as_str()));
        if scene.gesture_views.iter().any(|(_, gs)| gs.windows(2).any(|w| position(&w[0]) > position(&w[1]))) {
            return fail("a view's gesture recognizers in another order than the document's are not supported by this ibtool");
        }
        let mut gesture_objects = Vec::new();
        for r in gesture_listing(&recognizers)?.into_iter().map(|i| &recognizers[i]) {
            let (object, selectors) = gesture_recognizer(&mut vnib, module, *r, vc_id)?;
            gesture_objects.push((Value::New(object.named(format!("gesture {}", attr(*r, "id")?))), attr(*r, "id")?, selectors));
        }
        let mut placeholders = Vec::new();
        for (i, g) in gesture_order(&scene.gesture_views).iter().enumerate() {
            // A collection view controller's, which follow it, are defined
            // in its external objects (a corpus storyboard).
            let defined = if is_list { gesture_objects.iter_mut().find(|o| o.1 == g.as_str()) } else { None };
            let value = match defined {
                Some(o) => std::mem::replace(&mut o.0, reference(format!("gesture {g}"))),
                None => reference(format!("gesture {g}")),
            };
            placeholders.push((gesture_base + i + 1, value));
        }
        for (i, id) in referenced.iter().enumerate() {
            placeholders.push((object_base + i + 1, reference(format!("object {id}"))));
        }
        if !custom_objects.is_empty() {
            if embedded_here || is_list {
                return fail("a custom object in an embedded controller's scene is not supported by this ibtool");
            }
            if !controller_settings(vc, None)?.is_empty() || !view_segues.is_empty() || !own_segues.is_empty() {
                return fail("a custom object with these controller settings or segues is not supported by this ibtool");
            }
        }
        external.splice(0..0, placeholders);
        let external = segue::external_table(&mut vnib, external);
        let external = vnib.array("NSDictionary", external);
        swapper.push(("UIExternalObjectsTableForViewLoading", external));
        swapper.push(("UINibName", vnib.string(&view_nib_name)));
        swapper.extend(controller_identifiers(&mut vnib, vc)?);
        // Its toolbar items, as bar button items, are `UIToolbarItems` after
        // its identifier; listed after its navigation item, before the
        // item's bar button items, their custom views after those; their
        // custom views' outlets, actions and pairs as the navigation item's
        // (a corpus storyboard's two identified controllers, and a table view
        // controller's in another). Elsewhere, or
        // beside a navigation item's custom views, segues, recognizers or
        // later settings, they are refused.
        let toolbar: Vec<Node> = children(vc, "toolbarItems").flat_map(|t| children(t, "barButtonItem")).collect();
        let mut toolbar_names = Vec::new();
        let mut toolbar_views = Vec::new();
        if !toolbar.is_empty() {
            let later = vc.attribute("autoresizesArchivedViewToFullSize").is_some()
                || !controller_settings(vc, None)?.is_empty()
                || children(vc, "value").next().is_some();
            if embedded || is_collection || vc.attribute("storyboardIdentifier").is_none() || later || !recognizers.is_empty()
                || !view_segues.is_empty() || !own_segues.is_empty() || !bar_segues.is_empty() || bar_items.iter().any(|b| b.starts_with("view "))
            {
                return fail("toolbar items here, or beside these settings, segues or recognizers, are not supported by this ibtool");
            }
            let mut values = Vec::new();
            for b in &toolbar {
                let name = format!("toolbar item {}", attr(*b, "id")?);
                let (mut segues, mut responder_actions) = (Vec::new(), Vec::new());
                let object = bar_button_item(&mut vnib, *b, &name, vc_id, &mut bar_actions, &mut segues, None, &mut responder_actions, Some(&mut item_pairs))?;
                if !segues.is_empty() {
                    return fail("a toolbar item's segues are not supported by this ibtool");
                }
                values.push(Value::New(object.named(name.clone())));
                item_ids.push((attr(*b, "id")?.to_string(), name.clone()));
                toolbar_names.push(name);
                if let Some(v) = custom_view(*b) {
                    toolbar_views.push(view_name(attr(v, "id")?));
                }
            }
            swapper.push(("UIToolbarItems", vnib.array("NSArray", values)));
            // Their actions go with the navigation item's (`bar_events`).
            bar_items.extend(toolbar_names.iter().chain(&toolbar_views).cloned());
        }
        // Not resizing its archived view, after its identifiers, before its
        // segues (two probes).
        if vc.attribute("autoresizesArchivedViewToFullSize").is_some() {
            swapper.push(("UIAutoresizesArchivedViewToFullSize", Value::Bool(false)));
        }
        let place = SettingsPlace { embedded: false, deeper: false, segues: templates.array.is_some(), recognizers: !recognizers.is_empty(), roots: !scene_roots.is_empty() };
        check_settings_place(vc, vnib.platform, place)?;
        if let Some(array) = templates.array {
            swapper.push(("UIStoryboardSegueTemplates", array));
        }
        // Recognizers, custom objects and views kept alive in document
        // order.
        if !recognizers.is_empty() || !custom_objects.is_empty() || !scene_roots.is_empty() {
            let mut alive = Vec::new();
            for o in objects_node.children() {
                if scene_roots.contains(&o) {
                    alive.push(reference(view_name(attr(o, "id")?)));
                } else if o.tag_name().name().ends_with("GestureRecognizer") {
                    alive.push(reference(format!("gesture {}", attr(o, "id")?)));
                } else if o.has_tag_name("customObject") {
                    alive.push(reference(format!("object {}", attr(o, "id")?)));
                }
            }
            swapper.push(("UITopLevelObjectsToKeepAliveFromStoryboard", vnib.array("NSArray", alive)));
        }
        swapper.extend(controller_settings(vc, popover_size(vc)?)?);
        if vc.attribute("clearsSelectionOnViewWillAppear").is_some() {
            swapper.push(("UIClearsSelectionOnViewWillAppear", Value::Bool(false)));
        }
        let controller = if swapped {
            swapper.push(("UIClassName", vnib.string(&class_name)));
            swapper.push(("UIOriginalClassName", vnib.string(original_class)));
            Object::new("UIClassSwapper", swapper)
        } else {
            Object::new(original_class, swapper)
        };
        let mut controller = Value::New(controller.named("controller"));
        let mut connections = vec![outlet(&mut vnib, "storyboard", "controller", "storyboard")];
        if !object_outlets.is_empty() && (!gesture_outlets.is_empty() || !item_outlets.is_empty()) {
            return fail("outlets to custom objects beside outlets to gesture recognizers or custom views are not supported by this ibtool");
        }
        object_outlets.sort();
        for (property, id) in &object_outlets {
            if !custom_objects.iter().any(|o| o.attribute("id") == Some(id.as_str())) {
                return fail("a controller's outlet to another scene's custom object is not supported by this ibtool");
            }
            connections.push(outlet(&mut vnib, property, "controller", &format!("object {id}")));
        }
        // Several by name (a corpus storyboard's toolbar items).
        if !item_outlets.is_empty() && !gesture_outlets.is_empty() {
            return fail("outlets to custom views beside an outlet to a gesture recognizer are not supported by this ibtool");
        }
        // With those into views beside the controller (below).
        item_outlets.append(&mut beside_outlets);
        item_outlets.sort();
        for (property, view) in &item_outlets {
            connections.push(outlet(&mut vnib, property, "controller", view));
        }
        // Its outlets to its recognizers by name, after its storyboard
        // outlet and before their delegates' (three probes), and by name
        // with those to its bar button items (three probes).
        let mut named: Vec<(String, String)> = Vec::new();
        for (property, id) in &gesture_outlets {
            if !recognizers.iter().any(|r| r.attribute("id") == Some(id.as_str())) {
                return fail("a controller's outlet to another scene's gesture recognizer is not supported by this ibtool");
            }
            named.push((property.clone(), format!("gesture {id}")));
        }
        if !gesture_outlets.is_empty() && !bar_outlets.is_empty() {
            if recognizers.iter().any(|r| gesture_delegate(*r)) || !item_outlets.is_empty() || !object_outlets.is_empty() || embedded_here {
                return fail("outlets to bar button items and gesture recognizers beside delegates or other outlets are not supported by this ibtool");
            }
            for (property, id) in std::mem::take(&mut bar_outlets) {
                let name = item_ids.iter().find(|i| i.0 == id).map(|i| i.1.clone()).ok_or("an outlet to a bar button item this ibtool doesn't compile is not supported")?;
                named.push((property, name));
            }
        }
        named.sort();
        for (property, name) in &named {
            connections.push(outlet(&mut vnib, property, "controller", name));
        }
        // A recognizer's delegate outlet to the controller after its
        // storyboard outlet (one probe); several are not established.
        let delegates: Vec<&Node> = recognizers.iter().filter(|r| gesture_delegate(**r)).collect();
        if delegates.len() > 1 {
            return fail("several gesture recognizers' delegates are not supported by this ibtool");
        }
        for r in delegates {
            connections.push(outlet(&mut vnib, "delegate", &format!("gesture {}", attr(*r, "id")?), "controller"));
        }
        // A navigation controller's root nothing else loads has them in
        // the navigation controller's nib, with its outlets to custom views
        // (a corpus storyboard).
        let root_only = nav_root_only && !is_initial && !identified && !segue_destination;
        let mut embedded_bar_outlets = Vec::new();
        if embedded_here && root_only && !bar_outlets.is_empty() {
            embedded_bar_outlets = std::mem::take(&mut bar_outlets);
        }
        if !bar_outlets.is_empty() && (!gesture_outlets.is_empty() || !item_outlets.is_empty() || !object_outlets.is_empty() || embedded_here) {
            return fail("outlets to bar button items beside other outlets in the controller's nib, or of an embedded controller, are not supported by this ibtool");
        }
        bar_outlets.sort();
        for (property, id) in &bar_outlets {
            let name = item_ids.iter().find(|i| i.0 == *id).map(|i| i.1.clone()).ok_or("an outlet to a bar button item this ibtool doesn't compile is not supported")?;
            connections.push(outlet(&mut vnib, property, "controller", &name));
        }
        // A popover from a bar button item anchored on it: an outlet from
        // its template after the controller's (a corpus storyboard).
        for (i, (sg, item)) in bar_segues.iter().enumerate() {
            if sg.attribute("kind") == Some("popoverPresentation") {
                connections.push(outlet(&mut vnib, "anchorBarButtonItem", &format!("controller bar segue {i}"), item));
            }
        }
        connections.push(outlet(&mut vnib, "sceneViewController", "owner", "controller"));
        for t in &templates.outlets {
            connections.push(outlet(&mut vnib, "viewController", t, "controller"));
        }
        // Beside gesture recognizers, the bar items' actions and theirs go
        // together by selector (two probes); bar segues, custom views'
        // actions and shared selectors are refused there.
        let merged = !recognizers.is_empty() && !bar_items.is_empty();
        // Their segues' `perform:`s by selector with the rest (a corpus
        // storyboard's one).
        if merged && (templates.performs.len() > 1 || bar_actions.iter().any(|a| a.2 != 0) || !bar_responder.is_empty()) {
            return fail("a gesture recognizer beside several bar button items' segues or custom views' actions is not supported by this ibtool");
        }
        if !merged {
            connections.extend(bar_events(&mut vnib, &bar_items, &bar_actions, &templates.performs, &bar_responder, "controller")?);
        }
        // The scene's views beside the controller: in its nib, top-level
        // after the storyboard placeholder, kept alive, each compiled as a
        // plain subview is and listed breadth first by level with the
        // controller's own objects, its views' first; the controller's
        // outlets into them by name with its custom views', their actions
        // after the bar items' and their pairs the nib's (a corpus
        // storyboard). Beside recognizers, custom objects, segues or in
        // other controllers they are refused.
        let mut beside_values = Vec::new();
        let mut beside_levels: Vec<Vec<Value>> = Vec::new();
        let mut beside_events: Vec<(String, String, i64)> = Vec::new();
        let mut beside_pairs = Vec::new();
        if !scene_roots.is_empty() {
            if embedded || is_collection || !recognizers.is_empty() || !custom_objects.is_empty() {
                return fail("views beside a controller with recognizers or custom objects, or in an embedded or collection view controller, are not supported by this ibtool");
            }
            for r in &scene_roots {
                let mut xs = Scene::new(vc_id, module, *r, None);
                xs.constrained.extend(constrained_views(*r));
                let value = subview(&mut vnib, &mut xs, *r)?;
                if !xs.segues.is_empty() || !xs.view_outlets.is_empty() || !xs.control_outlets.is_empty() || !xs.gesture_views.is_empty()
                    || !xs.accessibility.is_empty() || !xs.containers.is_empty() || !xs.view_collections.is_empty()
                {
                    return fail("a view beside a controller with segues, outlets, recognizers, accessibility or container views is not supported by this ibtool");
                }
                beside_pairs.extend(std::mem::take(&mut xs.pairs).into_iter().map(|p| p.1));
                for (selector, source, mask, target) in std::mem::take(&mut xs.actions) {
                    if target != "upstream" {
                        return fail("a view beside a controller with actions on anything but the controller is not supported by this ibtool");
                    }
                    beside_events.push((selector, source, mask));
                }
                if !xs.safe_areas.is_empty() || !xs.scroll_guides.is_empty() {
                    return fail("a view beside a controller with a safe-area guide in use or scroll view guides is not supported by this ibtool");
                }
                // A view without a guide of its own is still listed with one
                // in a document that uses safe areas (25 probes).
                if r.document().root_element().attribute("useSafeAreas") == Some("YES")
                    && !children(*r, "viewLayoutGuide").any(|g| g.attribute("key") == Some("safeArea"))
                {
                    if !r.has_tag_name("view") {
                        return fail("something other than a plain view beside a controller without a safe-area guide is not supported by this ibtool");
                    }
                    xs.unused_guides.push(view_name(attr(*r, "id")?));
                }
                // Each level: each view's unused safe-area guide (a
                // placeholder), its constraints, then its subviews.
                let mut level = vec![view_name(attr(*r, "id")?)];
                let mut depth = 0;
                while !level.is_empty() {
                    let mut next_views = Vec::new();
                    let mut listed = Vec::new();
                    for v in &level {
                        for _ in xs.unused_guides.iter().filter(|g| *g == v) {
                            listed.push(table::cell_safe_area(&mut vnib));
                        }
                        listed.extend(xs.own_constraints.iter().filter(|c| &c.0 == v).map(|c| reference(c.1.clone())));
                        let subs: Vec<String> = xs.subviews.iter().filter(|s| s.0.as_ref() == Some(v)).map(|s| s.1.clone()).collect();
                        listed.extend(subs.iter().map(|s| reference(s.clone())));
                        next_views.extend(subs);
                    }
                    if beside_levels.len() <= depth {
                        beside_levels.push(Vec::new());
                    }
                    beside_levels[depth].extend(listed);
                    depth += 1;
                    level = next_views;
                }
                beside_values.push(value);
            }
        }
        let mut top = vec![owner, responder, storyboard];
        let mut objects = vec![reference("owner"), reference("responder"), reference("storyboard")];
        let beside_names: Vec<String> = scene_roots.iter().map(|r| attr(*r, "id").map(view_name)).collect::<Result<_, _>>()?;
        // A table view controller's follow it, top-level and in the objects,
        // defined where its keep-alive list names them (a corpus
        // storyboard).
        if is_list {
            let mut slots: Vec<Option<Value>> = beside_values.into_iter().map(Some).collect();
            if let Value::New(c) = &mut controller {
                if let Some((_, Value::New(alive))) = c.values.iter_mut().find(|v| v.0 == "UITopLevelObjectsToKeepAliveFromStoryboard") {
                    for (_, v) in alive.values.iter_mut() {
                        let at = match v {
                            Value::Ref(r) => beside_names.iter().position(|n| n == r),
                            _ => None,
                        };
                        if let Some(value) = at.and_then(|at| slots[at].take()) {
                            *v = value;
                        }
                    }
                }
            }
            if slots.iter().any(Option::is_some) {
                return fail("a view beside a table view controller its keep-alive list doesn't name is not supported by this ibtool");
            }
        } else {
            objects.extend(beside_names.iter().map(|n| reference(n.clone())));
            top.extend(beside_values);
        }
        // Their actions by selector, those with one selector in document
        // order (two probes).
        let mut gesture_actions: Vec<(String, &str)> = recognizers.iter()
            .filter_map(|r| gesture_objects.iter().find(|o| Some(o.1) == r.attribute("id")))
            .flat_map(|(_, id, selectors)| selectors.iter().map(|s| (s.clone(), *id))).collect();
        gesture_actions.sort_by(|a, b| a.0.cmp(&b.0));
        // Custom objects first, in reverse document order (three probes).
        for o in custom_objects.iter().rev() {
            let id = attr(*o, "id")?;
            let class = runtime_class_name(*o, module, "UICustomObject")?;
            let values = vec![("UIClassName", vnib.string(&class)), ("UIOriginalClassName", vnib.string("UICustomObject"))];
            top.push(Value::New(Object::new("UIClassSwapper", values).named(format!("object {id}"))));
            objects.push(reference(format!("object {id}")));
        }
        // A collection view controller's follow it (a corpus storyboard).
        let mut later_gestures = Vec::new();
        for (object, id, _) in gesture_objects {
            if is_list {
                later_gestures.push((object, id));
                continue;
            }
            top.push(object);
            objects.push(reference(format!("gesture {id}")));
        }
        let mut events: Vec<(String, String, String)> =
            gesture_actions.into_iter().map(|(selector, id)| (selector, format!("gesture {id}"), "controller".to_string())).collect();
        if merged {
            events.extend(bar_actions.iter().map(|(selector, item, _)| (selector.clone(), item.clone(), "controller".to_string())));
            events.extend(templates.performs.iter().map(|(item, template)| ("perform:".to_string(), item.clone(), template.clone())));
            events.sort_by(|a, b| a.0.cmp(&b.0));
            if events.windows(2).any(|w| w[0].0 == w[1].0) {
                return fail("gesture recognizers' and bar button items' actions sharing a selector are not supported by this ibtool");
            }
        }
        // A recognizer's segue: `perform:` on its template, by selector with
        // the recognizers' actions (three probes).
        if !gesture_performs.is_empty() {
            if merged {
                return fail("a gesture recognizer's segue beside bar button items is not supported by this ibtool");
            }
            events.extend(gesture_performs.into_iter().map(|(gesture, template)| ("perform:".to_string(), gesture, template)));
            events.sort_by(|a, b| a.0.cmp(&b.0));
        }
        for (selector, source, destination) in events {
            connections.push(event_connection(&mut vnib, &selector, &source, &destination));
        }
        for (selector, source, mask) in &beside_events {
            let label = vnib.string(selector);
            connections.push(Value::New(Object::new("UIRuntimeEventConnection", vec![
                ("UILabel", label),
                ("UISource", reference(source.clone())),
                ("UIDestination", reference("controller")),
                ("UIEventMask", Value::Int(*mask)),
            ])));
        }
        let mut beside_levels = beside_levels.into_iter();
        objects.push(reference("controller"));
        if is_list {
            objects.extend(beside_names.iter().map(|n| reference(n.clone())));
        }
        objects.extend(later_gestures.iter().map(|(_, id)| reference(format!("gesture {id}"))));
        objects.extend(beside_levels.next().unwrap_or_default());
        if child(vc, "navigationItem", "navigationItem").is_some() {
            objects.push(reference("navigation item"));
        }
        if has_tab_item {
            objects.push(reference("tab bar item"));
        }
        objects.extend(templates.objects);
        objects.extend(toolbar_names.iter().map(|b| reference(b.clone())));
        objects.extend(beside_levels.next().unwrap_or_default());
        objects.extend(bar_items.iter().filter(|b| !toolbar_names.contains(b) && !toolbar_views.contains(b)).map(|b| reference(b.clone())));
        objects.extend(toolbar_views.iter().map(|b| reference(b.clone())));
        objects.extend(beside_levels.flatten());
        top.push(controller);
        if is_list {
            top.extend(beside_names.iter().map(|n| reference(n.clone())));
        }
        top.extend(later_gestures.into_iter().map(|(object, _)| object));
        // The controller's runtime attributes are its own nib's.
        let mut pairs = runtime_attributes(&mut vnib, vc, "controller")?;
        // Its bar button items' too, after its own as the objects list
        // them (two corpus storyboards).
        pairs.extend(item_pairs);
        if !pairs.is_empty() && !beside_pairs.is_empty() {
            return fail("runtime attributes of both a controller and views beside it are not supported by this ibtool");
        }
        pairs.extend(beside_pairs);
        // A navigation controller's root has them in that nib too (two
        // probes and a corpus storyboard); other parents' children's are
        // refused.
        let nav_root = navs.iter().any(|n| n.2 == vc_id && n.3) && !held_children.contains(vc_id) && !in_held_nav(vc_id);
        if !pairs.is_empty() && embedded && !nav_root {
            return fail("an embedded controller's runtime attributes are not supported by this ibtool");
        }
        let vc_root = root_object_with_pairs(&mut vnib, top, objects, connections, pairs);
        if embedded {
            roots.insert(vc_id, RootController {
                vc,
                loadable: swapped,
                view_nib_name: view_nib_name.clone(),
                class_name: class_name.clone(),
                original_class,
                upstream_used,
                view_segues: view_segues.clone(),
                own_segues: own_segues.clone(),
                recognizers: recognizers.clone(),
                item_outlets: item_outlets.clone(),
                bar_outlets: embedded_bar_outlets.clone(),
                gesture_order: gesture_order(&scene.gesture_views).into_iter().cloned().collect(),
                module: module.map(str::to_string),
            });
        }
        if !is_initial && !identified && !segue_destination && !embedded {
            continue;
        }
        let mut scene_files = vec![(format!("{view_nib_name}.nib"), nib::archive(view_root)?)];
        let mut entry = None;
        if is_initial || identified || segue_destination {
            scene_files.push((format!("{vc_nib_name}.nib"), nib::archive(vc_root)?));
            entry = Some((vc_nib_name.clone(), is_initial, identified));
        }
        outputs.push((index, scene_files, entry));
    }
    // Each container's children, as `parent_controller_nib` takes them.
    let mut held_by: HashMap<usize, Vec<(&str, parent::Child)>> = HashMap::new();
    for (index, _, _, kids, _) in &parents {
        let mut held = Vec::new();
        for &(relationship, id) in kids {
            if let Some(&(_, nav, root_id, _)) = navs.iter().find(|n| attr(n.1, "id").ok() == Some(id)) {
                let Some(root) = roots.get(root_id) else { continue };
                held.push((relationship, parent::Child::Navigation(nav, root)));
            } else {
                let Some(root) = roots.get(id) else { continue };
                held.push((relationship, parent::Child::Controller(root)));
            }
        }
        if held.len() == kids.len() {
            held_by.insert(*index, held);
        }
    }
    let held_kids = |index: &usize| held_by.get(index).ok_or("a container's child is not in a supported scene".to_string());
    for &(index, nav, root_id, loadable) in &navs {
        if !loadable && held_children.contains(attr(nav, "id")?) {
            // Held by its parent's nib alone.
            continue;
        }
        // Nothing loads it: Xcode compiles neither it nor its root (one
        // corpus storyboard, three probes).
        if !loadable {
            continue;
        }
        // A child navigation controller a segue loads has its own nib
        // besides its place in its parent's (Xcode's master-detail
        // template); one loaded otherwise too is not established.
        // An identified one is as its parent holds it (a corpus storyboard's
        // split view child); an initial one isn't established.
        if held_children.contains(attr(nav, "id")?) && initial == Some(attr(nav, "id")?) {
            return fail("a child navigation controller that is loaded on its own too is not supported by this ibtool");
        }
        let swapped = initial == Some(attr(nav, "id")?) || nav.attribute("storyboardIdentifier").is_some();
        // A tab bar controller as its root, held in its nib.
        if let Some((parent_index, kind, node, _, _)) = parents.iter().find(|p| p.2.attribute("id") == Some(root_id)) {
            let held = held_kids(parent_index)?;
            let (name, bytes) = parent::parent_controller_nib(settings, module, *kind, *node, held, swapped, &nib_names, Some(nav))?;
            let entry = (name.clone(), initial == Some(attr(nav, "id")?), nav.attribute("storyboardIdentifier").is_some());
            outputs.push((index, vec![(format!("{name}.nib"), bytes)], Some(entry)));
            continue;
        }
        let root = roots.get(root_id).ok_or("a navigation controller's root view controller is not in a supported scene")?;
        let (name, bytes) = navigation_controller_nib(settings, module, nav, root, swapped, &nib_names)?;
        let entry = (name.clone(), initial == Some(attr(nav, "id")?), nav.attribute("storyboardIdentifier").is_some());
        outputs.push((index, vec![(format!("{name}.nib"), bytes)], Some(entry)));
    }
    for &(index, nav, loadable) in &rootless {
        let id = attr(nav, "id")?;
        if held_children.contains(id) {
            return fail("a child navigation controller without a root view controller is not supported by this ibtool");
        }
        if !loadable {
            continue;
        }
        let swapped = initial == Some(id) || nav.attribute("storyboardIdentifier").is_some();
        let (name, bytes) = rootless_navigation_controller_nib(settings, module, nav, swapped)?;
        let entry = (name.clone(), initial == Some(id), nav.attribute("storyboardIdentifier").is_some());
        outputs.push((index, vec![(format!("{name}.nib"), bytes)], Some(entry)));
    }
    for (index, kind, node, _, loadable) in &parents {
        let id = attr(*node, "id")?;
        // A navigation controller's root is in its nib alone (a corpus
        // storyboard); loaded on its own too it isn't established.
        if navs.iter().any(|n| n.2 == id && n.3) {
            if initial == Some(id) || node.attribute("storyboardIdentifier").is_some() {
                return fail("a navigation controller's root tab bar controller that is loaded on its own too is not supported by this ibtool");
            }
            continue;
        }
        if !loadable {
            return fail(format!("a {} nothing loads is not supported by this ibtool", kind.class()));
        }
        let held = held_kids(index)?;
        let swapped = initial == Some(id) || node.attribute("storyboardIdentifier").is_some();
        let (name, bytes) = parent::parent_controller_nib(settings, module, *kind, *node, held, swapped, &nib_names, None)?;
        let entry = (name.clone(), initial == Some(id), node.attribute("storyboardIdentifier").is_some());
        outputs.push((*index, vec![(format!("{name}.nib"), bytes)], Some(entry)));
    }
    outputs.sort_by_key(|o| o.0);
    let mut files = Vec::new();
    let mut identifiers = Vec::new();
    // The Info.plist lists the controllers in the order they load.
    let order = segue::load_order(&controllers, initial);
    let position = |index: usize| segue::scene_controller(scene_nodes[index]).and_then(|c| c.attribute("id")).and_then(|id| order.iter().position(|o| *o == id));
    let mut entries = Vec::new();
    for (index, scene_files, entry) in outputs {
        files.extend(scene_files);
        entries.extend(entry.map(|e| (position(index), e)));
    }
    entries.sort_by_key(|e| e.0.unwrap_or(usize::MAX));
    identifiers.extend(entries.into_iter().map(|e| e.1));
    // Xcode renames nibs whose names differ only in case and keeps one of
    // equal identifiers.
    let mut names: Vec<String> = files.iter().map(|(n, _)| n.to_lowercase()).collect();
    names.sort();
    if names.windows(2).any(|w| w[0] == w[1]) {
        return fail("storyboard identifiers that are equal ignoring case are not supported by this ibtool");
    }
    let mut info = Vec::new();
    // The entry point is the same object as its identifier's key when the
    // document names it; a generated name is made twice.
    let mut shared_entry = None;
    if initial.is_some() {
        let entry = identifiers.iter().find(|i| i.1).ok_or("the initial view controller is not in a supported scene")?;
        info.push(("UIStoryboardDesignatedEntryPointIdentifier", cf::Value::string(entry.0.clone())));
        if entry.2 {
            shared_entry = Some(entry.0.clone());
        }
    }
    // The identifiers' table is filled in document order (31 identifiers,
    // and a corpus storyboard's with a reference). Storyboard references are
    // added in the order their placeholders load, as the Info.plist lists
    // the controllers (four corpus storyboards, RxSwift's example's 15
    // references among them); one that doesn't load is refused where the
    // order would matter.
    let loaded: Vec<Option<usize>> = reference_ids.iter().map(|id| order.iter().position(|o| o == id)).collect();
    if loaded.iter().all(Option::is_some) {
        let mut paired: Vec<_> = loaded.into_iter().zip(references).collect();
        paired.sort_by_key(|p| p.0);
        references = paired.into_iter().map(|p| p.1).collect();
    }
    let keys: Vec<&str> = references.iter().map(|(n, _)| n.as_str()).collect();
    let reversed: Vec<&str> = keys.iter().rev().copied().collect();
    let in_order: Vec<&str> = cf::hash::table_order(&keys).into_iter().map(|i| keys[i]).collect();
    if !reference_ids.iter().all(|id| order.contains(id)) && in_order != cf::hash::table_order(&reversed).into_iter().map(|i| reversed[i]).collect::<Vec<_>>() {
        return fail("storyboard references whose Info.plist table's order would depend on the order Xcode adds them in are not supported by this ibtool");
    }
    info.push(("UIViewControllerIdentifiersToNibNames", cf::Value::dict(identifiers.iter().map(|(n, ..)| (n.clone(), cf::Value::string(n.clone()))))));
    if !references.is_empty() {
        info.push(("UIViewControllerIdentifiersToExternalStoryboardReferences", cf::Value::dict(references)));
    }
    // The version after the tables: without an entry point it comes before
    // the references where they would share a bucket (a corpus storyboard).
    info.push(("UIStoryboardVersion", cf::Value::Integer(1)));
    let info = cf::Value::dict(info);
    // In the external references, equal keys and values are one string
    // each (two probes).
    let share = |_: &cf::Value, at: &cf::binary::Position| {
        use cf::binary::Step;
        if let [Step::Value(k), Step::Value(_), _] = at {
            return k == "UIViewControllerIdentifiersToExternalStoryboardReferences";
        }
        let Some(entry) = &shared_entry else { return false };
        match at {
            [Step::Value(k)] => k == "UIStoryboardDesignatedEntryPointIdentifier",
            [Step::Value(k), Step::Key(id)] => k == "UIViewControllerIdentifiersToNibNames" && id == entry,
            _ => false,
        }
    };
    files.push(("Info.plist".into(), cf::binary::to_bytes_with(&info, &share, cf::binary::Dictionaries::Grown)));
    for v in root.descendants().filter(|d| d.has_tag_name("variation")) {
        // A placeholder constraint is removed at build time with its
        // variations (a probe, a corpus storyboard).
        if v.parent_element().is_some_and(|p| p.has_tag_name("constraint") && p.attribute("placeholder").is_some()) {
            continue;
        }
        let holder = v.parent_element().and_then(|p| p.attribute("id"));
        if !holder.is_some_and(|h| varied.iter().any(|v| v == h)) {
            return fail(format!("a variation of {} is not supported by this ibtool", holder.unwrap_or("a view")));
        }
    }
    Ok(Compiled { files })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_only_as_shown() {
        let check = |xml: &str| check_places(Document::parse(xml).unwrap().root_element()).is_ok();
        assert!(check(r#"<viewController><scrollView key="view" bounces="NO"/></viewController>"#));
        assert!(!check(r#"<objects><scrollView bounces="NO"/></objects>"#));
        assert!(check(r#"<subviews><scrollView bounces="NO"/></subviews>"#));
        assert!(check(r#"<tableViewController><tableView key="view" scrollEnabled="NO"/></tableViewController>"#));
        assert!(!check(r#"<viewController><tableView key="view" scrollEnabled="NO"/></viewController>"#));
        assert!(!check(r#"<items><barButtonItem enabled="NO"/></items>"#));
        let bar = |more: &str| check(&format!(r#"<navigationItem key="navigationItem"><barButtonItem enabled="NO" {more}/></navigationItem>"#));
        assert!(bar(r#"key="leftBarButtonItem" title="A""#) && bar(r#"key="backBarButtonItem" systemItem="add""#));
        assert!(!bar(r#"key="leftBarButtonItem" image="a" title="A""#) && !bar(r#"title="A""#));
        let reference = |holder: &str, more: &str| check(&format!(r#"<{holder}><imageReference key="image" image="star" catalog="system" {more}/></{holder}>"#));
        assert!(reference("buttonConfiguration", r#"symbolScale="small""#) && reference("state", r#"renderingMode="template""#));
        assert!(!reference("state", "") && !reference("imageView", ""));
        let scaled = r#"<preferredSymbolConfiguration key="k" scale="large"/>"#;
        assert!(check(&format!(r#"<state image="star">{scaled}</state>"#)) && !check(&format!("<state>{scaled}</state>")));
        assert!(check(&format!(r#"<buttonConfiguration image="star">{scaled}</buttonConfiguration>"#)));
        assert!(!check(r#"<buttonConfiguration image="star"><preferredSymbolConfiguration configurationType="pointSize"/></buttonConfiguration>"#));
    }

    #[test]
    fn cells_only_where_shown() {
        let check = |xml: &str| check_places(Document::parse(xml).unwrap().root_element()).is_ok();
        // In a xib, beside another object in one, a prototype, static.
        let places = |cell: &str| {
            [
                format!("<objects><placeholder/>{cell}</objects>"),
                format!("<objects><view/>{cell}</objects>"),
                format!("<tableView><prototypes>{cell}</prototypes></tableView>"),
                format!("<tableViewSection><cells>{cell}</cells></tableViewSection>"),
            ]
            .map(|x| check(&x))
        };
        assert_eq!(places(r#"<tableViewCell><edgeInsets key="layoutMargins"/></tableViewCell>"#), [true; 4]);
        assert_eq!(places("<tableViewCell><constraints/></tableViewCell>"), [true, false, true, false]);
        assert_eq!(places(r#"<tableViewCell selectionStyle="none"/>"#), [true, false, true, true]);
        assert_eq!(places(r#"<tableViewCell selectionStyle="blue"/>"#), [true, false, true, false]);
        let guide = |view: &str| format!(r#"<tableViewCell><{view}><viewLayoutGuide key="safeArea"/></{view}></tableViewCell>"#);
        assert_eq!(places(&guide("stackView")), [true, false, true, false]);
        assert_eq!(places(&guide("imageView")), [true, false, false, false]);
    }

    #[test]
    fn nothing_left_out() {
        let check = |xml: &str, storyboard| check_written(Document::parse(xml).unwrap().root_element(), storyboard, Platform::Ios).is_ok();
        assert!(check(r#"<label contentMode="left"/>"#, true));
        assert!(!check("<label/>", true));
        assert!(!check(r#"<textField opaque="NO"/>"#, true));
        assert!(!check("<viewController/>", true));
        assert!(check("<viewController/>", false));
        assert!(check(r#"<button><state key="normal" title=""/></button>"#, true));
        assert!(!check(r#"<button><state key="normal" title="A"/><state key="selected"/></button>"#, true));
        let symbol = |key: &str| format!(r#"<preferredSymbolConfiguration key="{key}" scale="large"/>"#);
        let (own, other) = (symbol("preferredSymbolConfiguration"), symbol("other"));
        assert!(check(&format!(r#"<state key="normal">{own}</state>"#), true) && !check(&format!(r#"<state key="normal">{other}</state>"#), true));
        assert!(check(&format!("<imageView>{own}</imageView>"), true) && !check(&format!("<imageView>{own}{own}</imageView>"), true));
        assert!(check(r#"<tableView translatesAutoresizingMaskIntoConstraints="NO"/>"#, true));
        assert!(!check("<tableView/>", true));
        let cell = |rest: &str| check(&format!(r#"<collectionViewCell><autoresizingMask key="autoresizingMask"/><view key="contentView"><subviews><view/></subviews></view><viewLayoutGuide key="safeArea" id="g"/>{rest}</collectionViewCell>"#), false);
        assert!(!cell(""));
        assert!(cell(r#"<constraints><constraint id="c"/></constraints>"#));
    }

    #[test]
    fn tvos_only_as_shown() {
        let check = |xml: &str| check_tvos(Document::parse(xml).unwrap().root_element()).is_ok();
        let view = |inside: &str| check(&format!(r#"<objects><view contentMode="scaleToFill" id="v"><subviews>{inside}</subviews></view></objects>"#));
        assert!(view(r#"<label preservesSuperviewLayoutMargins="YES"/>"#) && view(r#"<label baselineAdjustment="alignBaselines"/>"#));
        assert!(!view(r#"<label baselineAdjustment="none"/>"#) && !view("<slider/>") && !view(r#"<label unknown="1"/>"#));
        assert!(view(r#"<scrollView bounces="NO"/>"#) && !check(r#"<objects><viewController><scrollView key="view"/></viewController></objects>"#));
        let cell = |style: &str| check(&format!(r#"<objects><tableViewCell selectionStyle="{style}"/></objects>"#));
        assert!(cell("none") && !cell("gray"));
        let margin = |view: &str, to: &str| {
            let xml = format!(r#"<objects><view id="v"><subviews>{view}</subviews><constraints><constraint firstItem="w" firstAttribute="{to}"/></constraints></view></objects>"#);
            check(&xml)
        };
        assert!(margin(r#"<stackView id="w"/>"#, "leadingMargin"));
        let uneven = |view: &str, to: &str| margin(&format!(r#"<{view} id="w"><edgeInsets key="layoutMargins" top="8" left="2" bottom="8" right="5"/></{view}>"#), to);
        assert!(uneven("view", "centerXWithinMargins"));
        assert!(!uneven("button", "centerXWithinMargins"));
    }

    #[test]
    fn settings_only_where_measured() {
        let own = SettingsPlace::default();
        let held = SettingsPlace { embedded: true, ..own };
        let (segues, recognizers, roots) = (SettingsPlace { segues: true, ..own }, SettingsPlace { recognizers: true, ..own }, SettingsPlace { roots: true, ..own });
        let (bar, style) = (r#"hidesBottomBarWhenPushed="YES""#, r#"modalTransitionStyle="crossDissolve""#);
        let size = r#"><value key="contentSizeForViewInPopover"/></"#;
        let (view, table) = ("viewController", "tableViewController");
        for (tag, inside, place, ios, tvos) in [
            (view, bar, own, true, true),
            (view, bar, segues, true, true),
            (view, bar, SettingsPlace { recognizers: true, ..segues }, true, false),
            (view, bar, roots, true, false),
            (view, bar, SettingsPlace { roots: true, ..segues }, false, false),
            (view, bar, held, true, true),
            (view, style, held, true, false),
            (view, style, recognizers, true, false),
            (view, style, SettingsPlace { segues: true, ..held }, true, false),
            (view, style, SettingsPlace { segues: true, recognizers: true, ..held }, false, false),
            (view, style, SettingsPlace { deeper: true, ..held }, true, false),
            (view, style, SettingsPlace { deeper: true, segues: true, ..held }, false, false),
            (view, size, own, true, true),
            (table, size, own, true, false),
            (table, bar, held, true, true),
            (table, bar, segues, true, false),
        ] {
            let xml = if inside == size { format!("<{tag}{size}{tag}>") } else { format!("<{tag} {inside}/>") };
            let check = |platform| check_settings_place(Document::parse(&xml).unwrap().root_element(), platform, place).is_ok();
            assert_eq!((check(Platform::Ios), check(Platform::Tvos)), (ios, tvos), "{xml}");
        }
    }

    #[test]
    fn incomplete_documents_refused() {
        let doc = |xml: &str, f: &dyn Fn(Node) -> bool| f(Document::parse(xml).unwrap().root_element());
        let table = |xml: &str| doc(xml, &|n| table::check_table(n).is_ok());
        assert!(table("<tableView/>"));
        assert!(table(r#"<tableView dataMode="prototypes"><sections/></tableView>"#));
        assert!(table(r#"<tableView dataMode="static"><sections><tableViewSection><cells/></tableViewSection></sections></tableView>"#));
        // Sections in a table that isn't static, a static one without any, a
        // section without its cells.
        assert!(!table("<tableView><sections><tableViewSection><cells/></tableViewSection></sections></tableView>"));
        assert!(!table(r#"<tableView dataMode="static"/>"#));
        assert!(!table(r#"<tableView dataMode="static"><sections/></tableView>"#));
        assert!(!table(r#"<tableView dataMode="static"><sections><tableViewSection/></sections></tableView>"#));
        // A controller's relationship without its kind.
        let children = |kind: &str, xml: &str, f: &dyn Fn(Node) -> bool| doc(&xml.replace("KIND", kind), f);
        for (xml, f) in [
            (r#"<c><connections><segue destination="a" KIND relationship="viewControllers" id="s"/></connections></c>"#, &(|n: Node| tab::tab_children(n).is_ok()) as &dyn Fn(Node) -> bool),
            (r#"<c><connections><segue destination="a" KIND relationship="masterViewController" id="s"/></connections></c>"#, &|n| split::split_children(n).is_ok()),
            (r#"<c><connections><segue destination="a" KIND relationship="rootViewController" id="s"/></connections></c>"#, &|n| navigation_root(n).is_ok()),
        ] {
            assert!(children(r#"kind="relationship""#, xml, f), "{xml}");
            assert!(!children("", xml, f), "{xml}");
        }
    }

    #[test]
    fn symbols_only_where_listed() {
        let check = |resources: &str| {
            let xml = format!(r#"<document><objects><imageView image="star" catalog="system" id="v"/></objects>{resources}</document>"#);
            check_symbols(Document::parse(&xml).unwrap().root_element()).is_ok()
        };
        assert!(check(r#"<resources><image name="star" catalog="system" width="128" height="116"/></resources>"#));
        assert!(!check(r#"<resources><image name="star" width="128" height="116"/></resources>"#));
        assert!(!check("<resources/>"));
        assert!(!check(""));
    }

    #[test]
    fn numbers_come_before_other_ids() {
        let mut ids = ["9ab", "1xa-8J-nxM", "112", "B2", "a", "30", "4"];
        ids.sort_by_key(|i| id_order(i));
        assert_eq!(ids, ["4", "30", "112", "1xa-8J-nxM", "9ab", "B2", "a"]);
    }

    #[test]
    fn centres_within_uneven_margins() {
        // Xcode's legacy constants for a constant of 16 are 18, 19, 13 and 16.
        for (left, right, moved) in [("5", "9", -2.0), ("2", "7", -3.0), ("7", "2", 3.0), ("2", "2.5", 0.0)] {
            let xml = format!(r#"<view id="v"><edgeInsets key="layoutMargins" top="8" left="{left}" bottom="8" right="{right}"/><constraints><constraint firstItem="v"/></constraints></view>"#);
            let doc = Document::parse(&xml).unwrap();
            let c = doc.descendants().find(|d| d.has_tag_name("constraint")).unwrap();
            assert_eq!(margin_offset(c, Some("v"), "centerXWithinMargins", 0), Ok(moved));
        }
    }

    #[test]
    fn a_date_picker_keeps_its_dates() {
        let xml = r#"<datePicker><date key="maximumDate" timeIntervalSinceReferenceDate="20.5"/><date key="minimumDate" timeIntervalSinceReferenceDate="10"/></datePicker>"#;
        let doc = Document::parse(xml).unwrap();
        let times = |date| -> Vec<(&str, f64)> {
            let dates = picker_dates(doc.root_element(), date).unwrap();
            dates.iter().map(|(key, v)| match v {
                Value::New(o) => match o.values[..] {
                    [("NS.time", Value::Double(t))] => (*key, t),
                    _ => panic!("{key} without its time"),
                },
                _ => panic!("{key} isn't a date"),
            }).collect()
        };
        assert_eq!(times(None), [("UIMinimumDate", 10.0), ("UIMaximumDate", 20.5)]);
        assert_eq!(times(Some(5.0)), [("UIDate", 5.0), ("UIMinimumDate", 10.0), ("UIMaximumDate", 20.5)]);
    }
}
