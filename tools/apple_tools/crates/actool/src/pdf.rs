//! A vector set's PDF as Xcode stores it: not the file, but its page drawn
//! again into a new PDF by CoreGraphics (docs/clean-room/actool.md, "Exact
//! PDFs"). This replays a page of paths, fills, strokes, clips, colours,
//! line state, transforms, constant alpha, forms, transparency groups and soft
//! masks, and writes what CoreGraphics writes for them; anything else is an
//! error, and the file is stored as it is (relaxed).
//!
//! What CoreGraphics writes, from probes of Xcode 27's actool:
//! - PDF 1.3: the content stream (object 4), the page (1), its resources
//!   (3), the alpha states, each colour space's ICC profile and
//!   `[ /ICCBased … ]` array, the pages (2, with the media box), the catalog
//!   and the Info; the file's own ID, or zeros. Streams are zlib level 1.
//! - The content is `q Q`, then the drawing in `q … Q`. Its tokens are
//!   separated by a space, or a newline once a line has 73 characters; a
//!   rectangle's four operands are one token, as are a matrix's six.
//! - Numbers are read as `tokens` says and written as `number` says. Points
//!   and matrices are multiplied in the order whose last digits are
//!   CoreGraphics's: a number half a last digit off shows it.
//! - State is written only where it changes, before each painting: the line
//!   width, cap, join, miter limit and dash for strokes, then the fill
//!   colour and its alpha, then the stroke colour and its alpha. A colour is
//!   written again whenever its alpha changes; each alpha is an ExtGState
//!   of its own (`ca` or `CA`), shared by value. DeviceRGB and DeviceGray
//!   become ICC spaces (sRGB, Generic Gray Gamma 2.2), DeviceCMYK stays.
//! - A fill's path is transformed by the CTM; a stroke's is kept in user
//!   space inside `q <ctm> cm … Q` unless the CTM is the identity. A path
//!   that is one rectangle stays `re` where the CTM keeps it an upright
//!   rectangle; otherwise rectangles are written as their four lines.
//!   `v` and `y` become `c`; `F` is `f`; `s`, `b` and `b*` close the path.
//! - The overprint mode comes last, an ExtGState as the alphas are, where it
//!   changes; whether strokes are adjusted (`SA`) after the line state, and
//!   the rendering intent before the colours. Marked content, the flatness,
//!   the ExtGState entries with no effect here (`op false`, `AIS`,
//!   `BM /Normal`, `SMask /None`) and every Info entry but the producer and
//!   the creation date are left out.
//! - A clip is written before the painting it applies to: its paths in
//!   order, then the intersection of its rectangles. A clip restored away,
//!   or added other than after the written ones before anything is painted,
//!   takes `Q q` and every state again.
//! - A stroke's lone rectangle stays `re` (in user space) only where its
//!   CTM keeps it upright.
//! - A form's content takes its place, unless it's a group: that is a form of
//!   its own, with the box of what it paints. A soft mask is a state with one.

use std::rc::Rc;

use crate::shading::Shading;

use hayro::hayro_syntax::object::{Array, Dict, Name, Object, Stream};
use hayro::hayro_syntax::Pdf;

pub type Matrix = [f64; 6];
const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

fn fail<T>(msg: impl Into<String>) -> Result<T, String> {
    Err(msg.into())
}

/// A number as CoreGraphics writes it (100,000 of its own, near thresholds
/// and ties among them): 0 under 1e-6; within 1e-6 of an integer, that
/// integer; from 1 up, 7 significant digits without trailing zeros; under
/// 1, with the fewest decimals (from its first significant digit's, up to
/// 9) at which it is within 1e-5 of a whole number of their unit, keeping
/// zeros (0.0999999999 is 0.10), else 7 significant digits, zeros kept
/// (0.6939910). An error where it's too large to have been tried.
pub fn number(x: f64) -> Result<String, String> {
    let a = x.abs();
    if !(a < 1e8) {
        return Err(format!("the number {x:e} in a PDF is not supported by this actool"));
    }
    if a < 1e-6 {
        return Ok("0".into());
    }
    let whole = (a + 0.5).floor();
    let s = if (a - whole).abs() < 1e-6 {
        format!("{whole}")
    } else {
        // (`log10` of the double under 0.1 is -1.)
        let mut magnitude = a.log10().floor() as i32;
        if a < POWERS[(magnitude + 7) as usize] {
            magnitude -= 1;
        }
        let decimals = (6 - magnitude).max(0) as usize;
        if a >= 1.0 {
            let s = format!("{a:.decimals$}");
            if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
        } else {
            let near = |k: usize| {
                let y = a * POWERS[k + 7];
                (y - (y + 0.5).floor()).abs() <= 1e-5
            };
            let k = ((-magnitude).max(1) as usize..=decimals.min(9)).find(|&k| near(k)).unwrap_or(decimals);
            format!("{a:.k$}")
        }
    };
    Ok(if x < 0.0 && s != "0" { format!("-{s}") } else { s })
}

/// The powers of ten from 1e-7 on, each the nearest double.
const POWERS: [f64; 17] = [1e-7, 1e-6, 1e-5, 1e-4, 1e-3, 1e-2, 1e-1, 1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9];

/// Whether a transform takes the axes elsewhere than along the axes.
fn turned(m: &Matrix) -> bool {
    m[0] * m[1] != 0.0 || m[2] * m[3] != 0.0
}

pub fn multiply(a: &Matrix, b: &Matrix) -> Matrix {
    [
        a[0].mul_add(b[0], a[1] * b[2]),
        a[0].mul_add(b[1], a[1] * b[3]),
        a[2].mul_add(b[0], a[3] * b[2]),
        a[2].mul_add(b[1], a[3] * b[3]),
        a[4].mul_add(b[0], a[5] * b[2]) + b[4],
        a[4].mul_add(b[1], a[5] * b[3]) + b[5],
    ]
}

/// A point under `m`: one product rounded, the other fused into the sum
/// (48,000 coordinates half a last digit off; seven other orders are wrong
/// on 2 to 20 of them, this one on none).
pub fn apply(m: &Matrix, (x, y): (f64, f64)) -> (f64, f64) {
    (m[0].mul_add(x, m[2] * y) + m[4], m[1].mul_add(x, m[3] * y) + m[5])
}

/// The order of the steps is the one of 21 tried whose last digits are
/// CoreGraphics's (158,800 coordinates half a last digit off).
pub fn invert(m: &Matrix) -> Matrix {
    let r = 1.0 / m[0].mul_add(m[3], -m[1] * m[2]);
    let [a, b, c, d] = [m[3] * r, -m[1] * r, -m[2] * r, m[0] * r];
    [a, b, c, d, -m[5].mul_add(c, m[4] * a), -m[4].mul_add(b, m[5] * d)]
}

/// The point `m` takes to this one, as CoreGraphics finds the current
/// point: solved, not by the inverse (28,000 coordinates half a last digit
/// off, none wrong; by the inverse 2 in 100 are).
fn solved(m: &Matrix, (x, y): (f64, f64)) -> (f64, f64) {
    let (x, y) = (x - m[4], y - m[5]);
    let det = m[0].mul_add(m[3], -m[1] * m[2]);
    (x.mul_add(m[3], -y * m[2]) / det, y.mul_add(m[0], -x * m[1]) / det)
}

/// A stroke's path, which CoreGraphics keeps under the CTM, back in user
/// space: each point by the inverse (0.1 under a translation of 11.6 is
/// 0.0999999999999996; a probe), a rectangle by two of its corners.
fn untransformed(path: &[Segment], m: &Matrix) -> Vec<Segment> {
    let inverse = invert(m);
    let back = |x: f64, y: f64| apply(&inverse, (x, y));
    path.iter()
        .map(|s| match *s {
            Segment::Move(x, y) => {
                let (x, y) = back(x, y);
                Segment::Move(x, y)
            }
            Segment::Line(x, y) => {
                let (x, y) = back(x, y);
                Segment::Line(x, y)
            }
            Segment::Curve(c) => {
                let (a, b, e) = (back(c[0], c[1]), back(c[2], c[3]), back(c[4], c[5]));
                Segment::Curve([a.0, a.1, b.0, b.1, e.0, e.1])
            }
            Segment::Close => Segment::Close,
            Segment::Rect(x, y, w, h) => between(back(x, y), back(x + w, y + h)),
        })
        .collect()
}

/// The rectangle with these opposite corners.
fn between(a: (f64, f64), b: (f64, f64)) -> Segment {
    Segment::Rect(a.0.min(b.0), a.1.min(b.1), (a.0 - b.0).abs(), (a.1 - b.1).abs())
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Colour {
    Gray(f64),
    Rgb([f64; 3]),
    Cmyk([f64; 4]),
    /// In a colour space of the page's own, `Resources::profiles`' of that
    /// number: its components (one or three) and them.
    Icc(usize, usize, [f64; 3]),
    /// A gradient, `Resources::patterns`' of that number.
    Pattern(usize),
}

#[derive(Clone, PartialEq, Debug)]
enum Segment {
    Move(f64, f64),
    Line(f64, f64),
    Curve([f64; 6]),
    Close,
    Rect(f64, f64, f64, f64),
}

#[derive(Clone, PartialEq, Debug)]
struct Clip {
    path: Vec<Segment>,
    even_odd: bool,
}

#[derive(Clone)]
struct State {
    ctm: Matrix,
    fill: (Colour, f64),
    stroke: (Colour, f64),
    width: f64,
    cap: i64,
    join: i64,
    miter: f64,
    dash: (Vec<f64>, f64),
    /// Which clip this is: 0 for none, and another number whenever one is
    /// added that changes it. CoreGraphics writes a clip again that is made
    /// again, though it is the same.
    clip_number: usize,
    /// The clipping paths, in order.
    clip: Vec<Clip>,
    /// The rectangles clipped to, as their intersection.
    clip_rect: Option<[f64; 4]>,
    /// Whether that was clipped again by a wider one with a side of its own: a
    /// last bit decides whether CoreGraphics takes the two for one
    /// (`clipped_twice`).
    clip_doubt: bool,
    /// The overprint mode, `OPM`.
    overprint_mode: i64,
    /// The rendering intent.
    intent: &'static str,
    /// Whether strokes are adjusted, `SA`: as said, and as the last stroke
    /// had it. What is written goes by the latter (16 probes).
    adjust: bool,
    adjusted: bool,
    /// The alphas `ca` and `CA` say. Those in `fill` and `stroke` are 1
    /// after `cs` and `CS` until a colour or an alpha is set (14 probes).
    alphas: (f64, f64),
    blend: Blend,
    /// The soft mask, and which it is: another each time one is set.
    mask: Option<(usize, Rc<Mask>)>,
    /// What the clips made since the page or the group began leave, as sides.
    within: Option<[f64; 4]>,
    /// Whether a transform on the way here turned things off the axes.
    turned: bool,
    /// The clips as they were made, but for rectangles around the last one.
    made: Vec<Clip>,
}

/// How something is painted over what's below it, `BM`: those this actool knows.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Blend {
    #[default]
    Normal,
    Multiply,
    Overlay,
}

impl Blend {
    /// Of a name, or of an array of one.
    fn of(dict: &Dict) -> Option<Blend> {
        let name = dict.get::<Name>(b"BM").or_else(|| dict.get::<Array>(b"BM").and_then(|a| <[Name; 1]>::try_from(a.iter::<Name>().collect::<Vec<_>>()).ok()).map(|[n]| n))?;
        match name.as_ref() {
            b"Normal" | b"Compatible" => Some(Blend::Normal),
            b"Multiply" => Some(Blend::Multiply),
            b"Overlay" => Some(Blend::Overlay),
            _ => None,
        }
    }
}

/// What a page, a group or a mask paints, in order.
#[derive(Clone)]
enum Item {
    Paint(State, Vec<Segment>, &'static str),
    /// `sh`: a gradient over all the clip leaves, `Resources::shadings`' of that
    /// number.
    Shade(State, usize),
    /// An image, `Resources::images`' of that number, on the unit square.
    Image(State, usize),
    Group(State, Rc<Group>),
    /// What isn't painted, being beside what's left of the canvas; a group's box
    /// counts for that of one around it.
    Beside(State, Option<[f64; 4]>),
}

impl Item {
    fn state(&self) -> &State {
        let (Item::Paint(state, ..) | Item::Shade(state, _) | Item::Image(state, _) | Item::Group(state, _) | Item::Beside(state, _)) = self;
        state
    }
}

/// A transparency group: a form with `Group`.
struct Group {
    items: Vec<Item>,
    /// Its colour space, as in `Colour::Icc` or one of those below.
    space: usize,
    /// The sides of what it paints.
    bounds: [f64; 4],
}

/// A soft mask.
struct Mask {
    /// What it paints in its own space, as it's written, and in the page's.
    items: Vec<Item>,
    placed: Vec<Item>,
    /// The colour space it's drawn in, for one by luminosity.
    luminosity: Option<usize>,
    /// The colour around it then.
    backdrop: Vec<f64>,
    /// Its form's own box, cut to the page's as if they shared a space.
    bounds: [f64; 4],
    matrix: Matrix,
    /// The PostScript function its values go through.
    transfer: Option<Vec<u8>>,
}

impl State {
    /// The clip as written: its paths, then its rectangle.
    fn clips(&self) -> Vec<Clip> {
        let mut clips = self.clip.clone();
        if let Some([x, y, w, h]) = self.clip_rect {
            clips.push(Clip { path: vec![Segment::Rect(x, y, w, h)], even_odd: false });
        }
        clips
    }
}

impl State {
    fn initial() -> State {
        State {
            ctm: IDENTITY,
            fill: (Colour::Gray(0.0), 1.0),
            stroke: (Colour::Gray(0.0), 1.0),
            width: 1.0,
            cap: 0,
            join: 0,
            miter: 10.0,
            dash: (Vec::new(), 0.0),
            clip: Vec::new(),
            clip_rect: None,
            clip_doubt: false,
            overprint_mode: 0,
            intent: INTENTS[0],
            adjust: false,
            adjusted: false,
            alphas: (1.0, 1.0),
            blend: Blend::Normal,
            clip_number: 0,
            mask: None,
            within: None,
            turned: false,
            made: Vec::new(),
        }
    }
}

/// The rendering intents, the one a page begins with first; others are
/// ignored.
const INTENTS: [&str; 4] = ["RelativeColorimetric", "Perceptual", "Saturation", "AbsoluteColorimetric"];

enum Token {
    Number(f64),
    Name(String),
    Array(Vec<f64>),
    /// A dictionary, a string or an array of other than numbers, which only
    /// marks have here, and nothing written needs.
    Other,
    Operator(String),
}

/// The end of the array, dictionary or string that begins at `i`.
fn composite(data: &[u8], mut i: usize) -> Option<usize> {
    let mut open = Vec::new();
    loop {
        match *data.get(i)? {
            b'(' => {
                let mut depth = 0;
                loop {
                    match *data.get(i)? {
                        b'\\' => i += 1,
                        b'(' => depth += 1,
                        b')' => depth -= 1,
                        _ => {}
                    }
                    i += 1;
                    if depth == 0 {
                        break;
                    }
                }
            }
            b'<' if data.get(i + 1) == Some(&b'<') => {
                open.push(b'<');
                i += 2;
            }
            b'<' => i += data[i..].iter().position(|c| *c == b'>')? + 1,
            b'[' => {
                open.push(b'[');
                i += 1;
            }
            b']' => {
                open.pop().filter(|o| *o == b'[')?;
                i += 1;
            }
            b'>' if data.get(i + 1) == Some(&b'>') => {
                open.pop().filter(|o| *o == b'<')?;
                i += 2;
            }
            _ => i += 1,
        }
        if open.is_empty() {
            return Some(i);
        }
    }
}

fn tokens(data: &[u8]) -> Result<Vec<Token>, String> {
    let mut out = Vec::new();
    let mut i = 0;
    let delimiter = |c: u8| b"()<>[]{}/%".contains(&c);
    let space = |c: u8| b"\0\t\n\x0c\r ".contains(&c);
    let word = |i: &mut usize| {
        let start = *i;
        while *i < data.len() && !space(data[*i]) && !delimiter(data[*i]) {
            *i += 1;
        }
        &data[start..*i]
    };
    // `next` is the byte that follows it, if any.
    let parse_number = |w: &[u8], next: Option<&u8>| -> Option<f64> {
        let s = std::str::from_utf8(w).ok()?;
        if s.is_empty() || !s.bytes().all(|c| c.is_ascii_digit() || b"+-.".contains(&c)) {
            return None;
        }
        // Up to eight digits, zeros after the point counted, are read as a whole number times a
        // power of ten, which may be the double beside the nearest; more as
        // the nearest (2,400 numbers half a last digit off, 8 to 26 digits).
        // So are all that something other than a space or the end of a line
        // follows, a `]` or a tab as well (3,000 numbers for each of nine).
        let (sign, digits) = s.strip_prefix('-').map_or((1.0, s.strip_prefix('+').unwrap_or(s)), |d| (-1.0, d));
        if let Some((whole, part)) = digits.split_once('.') {
            let all = [whole, part].concat();
            let quick = matches!(next, Some(b' ' | b'\n' | b'\r'));
            if quick && !part.is_empty() && whole.trim_start_matches('0').len() + part.len() <= 8 {
                if let (Ok(n), Ok(power)) = (all.parse::<f64>(), format!("1e-{}", part.len()).parse::<f64>()) {
                    return Some(sign * (n * power));
                }
            }
        }
        s.parse::<f64>().ok().or_else(|| if s.ends_with('.') { s.trim_end_matches('.').parse().ok() } else { None })
    };
    while i < data.len() {
        let c = data[i];
        if space(c) {
            i += 1;
        } else if c == b'%' {
            while i < data.len() && data[i] != b'\n' && data[i] != b'\r' {
                i += 1;
            }
        } else if c == b'/' {
            i += 1;
            let w = word(&mut i);
            if w.contains(&b'#') {
                return fail("a PDF name with an escape is not supported by this actool");
            }
            out.push(Token::Name(String::from_utf8_lossy(w).into_owned()));
        } else if c == b'[' {
            let end = composite(data, i).ok_or("an unterminated array in a PDF's content")?;
            let inside = &data[i + 1..end - 1];
            i = end;
            let mut at = 0;
            let words = inside.split(|c| space(*c)).map(|w| {
                at += w.len() + 1;
                (w, inside.get(at - 1))
            });
            out.push(words.filter(|w| !w.0.is_empty()).map(|(w, next)| parse_number(w, next)).collect::<Option<_>>().map_or(Token::Other, Token::Array));
        } else if data[i..].starts_with(b"<<") || c == b'(' || c == b'<' {
            i = composite(data, i).ok_or("an unterminated string or dictionary in a PDF's content")?;
            out.push(Token::Other);
        } else if delimiter(c) {
            return fail(format!("'{}' in a PDF's content is not supported by this actool", c as char));
        } else {
            let w = word(&mut i);
            match parse_number(w, data.get(i)) {
                Some(n) => out.push(Token::Number(n)),
                None => out.push(Token::Operator(String::from_utf8_lossy(w).into_owned())),
            }
        }
    }
    Ok(out)
}

/// Generic Gray Gamma 2.2 and sRGB, for the Device spaces, in
/// `Resources::profiles`' numbers.
const GRAY: usize = 0;
const SRGB: usize = 1;
/// The Mac's `Generic RGB Profile.icc`, a group's space where it says none;
/// and two that are written as names.
const GENERIC: usize = usize::MAX;
const DEVICE_GRAY: usize = usize::MAX - 1;
const DEVICE_CMYK: usize = usize::MAX - 2;
const DEVICE_RGB: usize = usize::MAX - 3;

/// The colour spaces and states (alphas, overprint modes) the content names,
/// in order of use, and the profiles of the page's own spaces, from 2 on.
#[derive(Default)]
struct Resources {
    profiles: Vec<Profile>,
    shadings: Vec<(Source, Rc<Shading>)>,
    patterns: Vec<Pattern>,
    images: Vec<(Source, Rc<crate::pdfimage::Image>)>,
}

/// What tells an object of the page's: where it lies. (hayro gives one inside
/// another the other's number.)
#[derive(Clone, Copy, PartialEq)]
struct Source(usize, usize);

impl Source {
    fn of(dict: &Dict) -> Source {
        Source(dict.data().as_ptr() as usize, dict.data().len())
    }
}

/// A gradient painted with: one for each content stream that names it, and for
/// each place it's painted from.
struct Pattern {
    source: Source,
    stream: usize,
    /// Its own matrix, then what `Reader::base` was; and to the page's space.
    own: Matrix,
    base: Matrix,
    matrix: Matrix,
    shading: usize,
}

/// An ICC profile of a page's.
struct Profile {
    components: usize,
    /// As CoreGraphics writes it.
    data: Vec<u8>,
    /// Whether a fill in it has the bytes of one in sRGB, for each
    /// component's `floor(v · 255 + 0.5)`.
    srgb: bool,
    /// How its colours are drawn, where that's known.
    space: Option<crate::deep::Space>,
    /// Whether 0 in it is black and 1 white.
    ends: bool,
}

/// The SHA-256 of a profile.
fn sha256(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

/// The Mac's `sRGB Profile.icc`, `Generic Gray Gamma 2.2 Profile.icc` and
/// `Display P3.icc`, and the ICC's `sRGB2014.icc`.
const SRGB_SHA: &str = "2b3aa1645779a9e634744faf9b01e9102b0c9b88fd6deced7934df86b949af7e";
const GRAY_SHA: &str = "73d504558e7d03ef4ff2676ba62c7553ee5bd856b45da2d330e33e012ad61fb3";
const P3_SHA: &str = "0ff6958f98684c61f6bbdce1368ddeaf3873baf84545baba482e920d92a914c0";
const SRGB2014_SHA: &str = "384b832de3412066743b52a75ee906b6fb9fb8d9e09e936fc2c43223815c6e0a";

impl Resources {
    /// The number of a page's profile. CoreGraphics writes one
    /// without an ID in its header (bytes 84 to 99) as it is: seven of the
    /// app survey's and 20 of ours and the Mac's. It keeps an ID that is
    /// right, leaves out one that isn't, and knows some profiles by theirs
    /// and writes the Mac's own for them (Display P3's): but for two that
    /// are known, one with an ID is refused.
    fn profile(&mut self, data: &[u8], components: usize) -> Result<usize, String> {
        let refuse = || fail("a PDF with a colour profile of this kind is not supported by this actool");
        let kind: &[u8] = if components == 1 { b"GRAY" } else { b"RGB " };
        if data.len() < 132 || &data[36..40] != b"acsp" || &data[16..20] != kind || u32::from_be_bytes([data[0], data[1], data[2], data[3]]) as usize != data.len() {
            return refuse();
        }
        let mut written = data.to_vec();
        written[84..100].fill(0);
        let mut sha = sha256(&written);
        if written != data && sha != P3_SHA {
            sha = sha256(data);
            if sha != SRGB2014_SHA {
                return refuse();
            }
            written = data.to_vec();
        }
        if sha == SRGB_SHA {
            return Ok(SRGB);
        }
        if sha == GRAY_SHA {
            return Ok(GRAY);
        }
        if let Some(i) = self.profiles.iter().position(|p| p.data == written) {
            return Ok(i + 2);
        }
        let space = crate::deep::Space::of(data);
        self.profiles.push(Profile { components, data: written, srgb: sha == SRGB2014_SHA, space, ends: crate::colour::from_black_to_white(data) });
        Ok(self.profiles.len() + 1)
    }
}

/// How a gradient fills a clip.
#[derive(Clone, Copy, PartialEq)]
pub struct Whole {
    /// With an opacity of just 1 (0.9994, 255 too, mixes otherwise).
    pub opaque: bool,
    /// Whether the clip is kept as a rectangle (`Through::rect`): one that was
    /// mirrored covers as a path does.
    pub rect: bool,
}

/// A fill of a page this actool can draw as CoreGraphics does
/// (crate::cgraster): its path in page space (the CTM applied), its rule
/// and its colour as sRGB bytes, `floor(v · (alpha · 255) + 0.5)`.
#[derive(Clone)]
pub struct Fill {
    pub path: Vec<crate::cgraster::Element>,
    pub even_odd: bool,
    /// The path it's painted through.
    pub clip: Option<Through>,
    /// The path is stroked so, instead of filled.
    pub stroke: Option<Stroke>,
    /// Where the path is a stroke's outline already, whether that stroke is off
    /// level by a hair (cgstroke::off_level).
    pub hair: Option<bool>,
    /// Premultiplied.
    pub colour: [u8; 4],
    /// The same in 16 bits of Display P3, where a page with colours outside
    /// sRGB could be drawn with it (crate::deep).
    pub deep: Option<crate::deep::Colour>,
    /// Painted with this instead of the colour, in pixels.
    pub gradient: Option<crate::gradient::Gradient>,
    /// Or with this, and what takes its space to the page's.
    pub shading: Option<(Rc<Shading>, Matrix)>,
    /// Where the path is a clip that a gradient fills whole (`sh`).
    pub whole: Option<Whole>,
    /// Or where this is painted through it, the unit square taken to the page's
    /// by the matrix.
    pub image: Option<(Rc<crate::pdfimage::Image>, Matrix)>,
    /// Instead of the path.
    pub layer: Option<Layer>,
    pub blend: Blend,
}

/// Fills drawn apart, then over what is there with this opacity.
#[derive(Clone)]
pub struct Layer {
    pub fills: Vec<Fill>,
    pub opacity: u8,
    /// The same, not rounded.
    pub alpha: f64,
    /// Whether it's a group of sRGB's own (`/DeviceRGB`), rather than of the
    /// space it's painted in.
    pub srgb: bool,
    pub mask: Option<LayerMask>,
    /// Whether it's one painting straight through its mask, which its coverage
    /// is multiplied with first, rather than a group.
    pub direct: bool,
}

/// Fills drawn apart whose alpha or, of greys over black, whose colour is a
/// layer's coverage.
#[derive(Clone)]
pub struct LayerMask {
    pub fills: Vec<Fill>,
    pub luminosity: bool,
    /// The sides of its box, in page space.
    pub bounds: [f64; 4],
}

/// A clip, in page space.
#[derive(Clone)]
pub struct Through {
    pub path: Vec<crate::cgraster::Element>,
    pub even_odd: bool,
    /// Whether CoreGraphics has it as a rectangle: a lone upright one, drawn
    /// from any corner either way round, but not a `re` that a transform
    /// mirrors (5,000 boxes).
    pub rect: bool,
    /// Whether that hangs on a last bit.
    pub doubt: bool,
    /// Whether it's an SVG's, where what was painted through it counts for
    /// what comes after (a page where that would show isn't drawn:
    /// `clipped_twice`).
    pub svg: bool,
    /// Whether that is one `rect`.
    pub element: bool,
    /// Which element's it is.
    pub of: u32,
}

/// How a path is stroked.
#[derive(Clone)]
pub struct Stroke {
    /// In page space.
    pub width: f64,
    pub style: crate::cgstroke::Style,
    /// Whether the CTM mirrors, which the outline is made before.
    pub mirrored: bool,
    /// Whether there is no CTM, so that the path's numbers are its own.
    pub plain: bool,
    /// The path as a thin one is drawn along it, where that isn't the fill's
    /// (`as_written`).
    pub thin: Option<Vec<crate::cgraster::Element>>,
    /// Whether the CTM turns, so that the width's last bit isn't known.
    pub turned: bool,
}

/// What an ExtGState sets.
#[derive(Clone)]
enum Setting {
    Number(&'static str, f64),
    Blend(Blend),
    Mask(usize, Rc<Mask>),
    NoMask,
}

/// The file as it's written: its objects, and what its streams share. A
/// colour space takes a name and an object when a stream first uses it, a
/// state a name, and its object when that stream's resources are written; the
/// two themselves follow the page and its forms, then the masks with theirs.
struct Document<'a> {
    file: Vec<u8>,
    offsets: Vec<(usize, usize)>,
    /// The next object's number.
    next: usize,
    /// Each with its object, and whether that's written.
    spaces: Vec<(usize, Option<usize>, bool)>,
    states: Vec<(Setting, Option<usize>, bool)>,
    /// The gradients by their numbers in the resources, likewise; those painted
    /// with, which take a name in order, and the rest of theirs.
    patterns: Vec<(usize, usize, bool)>,
    shadings: Vec<(usize, usize, bool)>,
    /// The images, in the order they're named: which one, whether it's its
    /// mask, and its object.
    images: Vec<(usize, bool, usize)>,
    images_written: usize,
    /// How many forms there are, and whether one is a group.
    forms: usize,
    grouped: bool,
    /// The gradients' and the masks' functions, written after the catalog.
    transfers: Vec<(usize, String, Vec<u8>)>,
    queue: std::collections::VecDeque<Form>,
    resources: &'a Resources,
    profile: &'a dyn Fn(usize) -> Result<Vec<u8>, String>,
}

/// What a stream names: spaces and states by their place in the document's,
/// and forms.
#[derive(Default)]
struct Used {
    spaces: Vec<usize>,
    states: Vec<usize>,
    patterns: Vec<usize>,
    shadings: Vec<usize>,
    images: Vec<usize>,
    forms: Vec<Form>,
}

/// A form to be written: its name's number and its objects.
struct Form {
    number: usize,
    resources: usize,
    object: usize,
    group: Rc<Group>,
}

/// The content CoreGraphics writes, as tokens.
struct Writer<'a, 'b> {
    /// Whether this is a group's content.
    grouped: bool,
    /// The paths of the written clip.
    written_paths: Vec<Clip>,
    document: &'a mut Document<'b>,
    used: Used,
    out: Vec<String>,
    /// What the written content has set, inside its `q`.
    written: State,
    open: bool,
    /// Whether anything is painted since the last `q`.
    painted: bool,
    /// Whether that's a path.
    drawn: bool,
    /// Whether a group's alpha has been set, which leaves the colour to be
    /// written again.
    recolour: bool,
    /// The first number that can't be written as CoreGraphics would.
    error: Option<String>,
}

/// A page's items as fills this actool draws as CoreGraphics does.
struct Drawer<'a> {
    fills: Vec<Fill>,
    /// The rectangle last painted through, after those around it
    /// and whether without a mask (`clipped_twice`).
    through: Vec<([f64; 4], bool)>,
    /// The page's size.
    size: (f64, f64),
    /// Pixels to a point, a watch's own factor in it.
    scale: f64,
    resources: &'a Resources,
    /// Those a group's colours come out of as they went in.
    spaces: &'a [usize],
    /// Whether these are a group's or a mask's.
    apart: bool,
}

impl Writer<'_, '_> {
    fn push(&mut self, s: impl Into<String>) {
        self.out.push(s.into());
    }

    /// A rectangle's operands are written as one, never across lines.
    fn rect(&mut self, x: f64, y: f64, w: f64, h: f64) {
        let operands = [x, y, w, h].map(|v| self.num(v)).join(" ");
        self.push(operands);
        self.push("re");
    }

    /// A number, or an empty token after noting the first that can't be
    /// written as CoreGraphics would.
    fn num(&mut self, x: f64) -> String {
        number(x).unwrap_or_else(|e| {
            self.error.get_or_insert(e);
            String::new()
        })
    }

    fn numbers(&mut self, v: &[f64]) {
        for &x in v {
            let n = self.num(x);
            self.push(n);
        }
    }

    fn colour(&mut self, (colour, alpha): (Colour, f64), stroke: bool) {
        let (cs, sc, k, a) = if stroke { ("CS", "SC", "K", "CA") } else { ("cs", "sc", "k", "ca") };
        let before = if stroke { self.written.stroke.0 } else { self.written.fill.0 };
        let mut early = false;
        match colour {
            Colour::Gray(_) | Colour::Rgb(_) | Colour::Icc(..) => {
                let (space, values) = match colour {
                    Colour::Gray(g) => (GRAY, vec![g]),
                    Colour::Icc(space, n, c) => (space, c[..n].to_vec()),
                    Colour::Rgb(c) => (SRGB, c.to_vec()),
                    Colour::Cmyk(_) | Colour::Pattern(_) => unreachable!(),
                };
                // The space is written again after a colour in a Device
                // space, not after one in this space by its profile (72
                // pairs of colours).
                if !matches!(before, Colour::Icc(s, ..) if s == space) {
                    let name = self.space(space);
                    self.push(name);
                    self.push(cs);
                }
                self.numbers(&values);
                self.push(sc);
            }
            Colour::Cmyk(c) => {
                self.numbers(&c);
                self.push(k);
            }
            Colour::Pattern(p) => {
                if !matches!(before, Colour::Pattern(_)) {
                    self.push("/Pattern");
                    self.push(cs);
                    // (Begun with in a form that is moved, the alpha comes
                    // between, but after a path is painted there: 16
                    // probes.)
                    early = !self.drawn && self.document.resources.patterns[p].base != IDENTITY;
                    if early {
                        self.alpha(a, alpha, stroke);
                    }
                }
                let i = self.document.pattern(p);
                if !self.used.patterns.contains(&i) {
                    self.used.patterns.push(i);
                }
                self.push(format!("/P{}", i + 1));
                self.push(if stroke { "SCN" } else { "scn" });
            }
        }
        if !early {
            self.alpha(a, alpha, stroke);
        }
        if stroke {
            self.written.stroke = (colour, alpha);
        } else {
            self.written.fill = (colour, alpha);
        }
    }

    /// The state of an alpha that's another than the written one.
    fn alpha(&mut self, key: &'static str, alpha: f64, stroke: bool) {
        if alpha != if stroke { self.written.stroke.1 } else { self.written.fill.1 } {
            let name = self.number_state(key, alpha);
            self.push(name);
            self.push("gs");
        }
    }

    fn path(&mut self, path: &[Segment]) {
        for s in path {
            match *s {
                Segment::Move(x, y) => {
                    self.numbers(&[x, y]);
                    self.push("m");
                }
                Segment::Line(x, y) => {
                    self.numbers(&[x, y]);
                    self.push("l");
                }
                Segment::Curve(c) => {
                    self.numbers(&c);
                    self.push("c");
                }
                Segment::Close => self.push("h"),
                Segment::Rect(x, y, w, h) => self.rect(x, y, w, h),
            }
        }
    }

    /// The clip `state` has, written: added to the written one before
    /// anything is painted under it, or else after `Q q` and every state
    /// again.
    fn clip(&mut self, state: &State, new: bool) {
        // On the page and in a mask a clip is another each time it's made; in a
        // group it's told by what it's made of, and more that cuts nothing off
        // passes silently (but not its going again).
        let same = if !self.grouped {
            self.written.clip_number == state.clip_number
        } else if self.written.made == state.made {
            true
        } else {
            state.made.starts_with(&self.written.made) && state.clip == self.written_paths && left_by(&state.made) == left_by(&self.written.made) && state.clip_rect != Some([0.0; 4])
        };
        // Another rectangle that leaves the same box is written in some pages
        // and not in others.
        if self.grouped && !same && !new && !self.written.made.starts_with(&state.made) && state.clip == self.written_paths && left_by(&state.made) == left_by(&self.written.made) && state.clip_rect != Some([0.0; 4]) {
            self.error.get_or_insert("clips in a PDF's group that leave the same box are not supported by this actool".into());
        }
        // Back from a rectangle that cut nothing off: mostly again after `Q q`,
        // but in 3 of some 30 random pages not, for a reason not found.
        let rects = |made: &[Clip]| made.iter().all(|c| matches!(c.path[..], [Segment::Rect(..)]));
        if self.grouped && !same && rects(&self.written.made) && self.written.made.starts_with(&state.made) && !state.made.is_empty() && left_by(&state.made) == left_by(&self.written.made) {
            self.error.get_or_insert("a clip in a PDF's group that cuts nothing off is not supported by this actool".into());
        }
        self.written.made = state.made.clone();
        self.written_paths = state.clip.clone();
        if same && !new {
            self.written.clip_number = state.clip_number;
            return;
        }
        let clip = &state.clips();
        // (`written.clip` holds the written clips, rectangle included.)
        let from = if clip.starts_with(&self.written.clip) && !self.painted {
            self.written.clip.len()
        } else {
            self.push("Q");
            self.push("q");
            self.written = State::initial();
            (self.painted, self.drawn) = (false, false);
            self.recolour = false;
            0
        };
        for c in &clip[from..] {
            self.path(&c.path);
            self.push(if c.even_odd { "W*" } else { "W" });
            self.push("n");
        }
        self.written.clip = clip.to_vec();
        self.written.clip_number = state.clip_number;
        self.written.made = state.made.clone();
    }

    /// `/CsN` for a space.
    fn space(&mut self, space: usize) -> String {
        let i = self.document.space(space);
        if !self.used.spaces.contains(&i) {
            self.used.spaces.push(i);
        }
        format!("/Cs{}", i + 1)
    }

    /// The state that sets this: one for all the values written alike.
    fn state(&mut self, setting: Setting) -> String {
        let same = |s: &Setting| match (s, &setting) {
            (Setting::Number(a, x), Setting::Number(b, y)) => a == b && x == y,
            (Setting::Mask(a, _), Setting::Mask(b, _)) => a == b,
            (Setting::NoMask, Setting::NoMask) => true,
            (Setting::Blend(a), Setting::Blend(b)) => a == b,
            _ => false,
        };
        let states = &mut self.document.states;
        let i = states.iter().position(|(s, ..)| same(s)).unwrap_or_else(|| {
            states.push((setting, None, false));
            states.len() - 1
        });
        if !self.used.states.contains(&i) {
            self.used.states.push(i);
        }
        format!("/Gs{}", i + 1)
    }

    fn number_state(&mut self, key: &'static str, value: f64) -> String {
        self.state(Setting::Number(key, four_decimals(value)))
    }

    /// The blend mode, where it's another: after the mask.
    fn blend(&mut self, state: &State) {
        if state.blend != self.written.blend {
            if state.overprint_mode != 0 {
                self.error.get_or_insert("a blend mode with an overprint mode in a PDF is not supported by this actool".into());
            }
            let name = self.state(Setting::Blend(state.blend));
            self.push(name);
            self.push("gs");
            self.written.blend = state.blend;
        }
    }

    /// The overprint mode, where it's another: after the alpha, before the mask.
    fn overprint(&mut self, state: &State) {
        if state.overprint_mode != self.written.overprint_mode {
            let name = self.number_state("OPM", state.overprint_mode as f64);
            self.push(name);
            self.push("gs");
            self.written.overprint_mode = state.overprint_mode;
        }
    }

    /// The soft mask, where it's another.
    fn mask(&mut self, state: &State) {
        let number = |s: &State| s.mask.as_ref().map(|m| m.0);
        if number(state) == number(&self.written) {
            return;
        }
        let name = self.state(state.mask.as_ref().map_or(Setting::NoMask, |(n, m)| Setting::Mask(*n, m.clone())));
        self.push(name);
        self.push("gs");
        self.written.mask = state.mask.clone();
    }

    /// A group: always under a clip of its own, with the alpha of the fills.
    fn group(&mut self, state: &State, group: &Rc<Group>) {
        self.begin();
        self.clip(state, self.painted);
        if state.fill.1 != self.written.fill.1 {
            let name = self.number_state("ca", state.fill.1);
            self.push(name);
            self.push("gs");
            self.written.fill.1 = state.fill.1;
            self.recolour = true;
        }
        self.overprint(state);
        self.mask(state);
        self.blend(state);
        let (number, resources, object) = self.document.form();
        self.document.grouped = true;
        self.used.forms.push(Form { number, resources, object, group: group.clone() });
        self.push(format!("/Fm{number}"));
        self.push("Do");
        self.painted = true;
    }

    /// A gradient over the clip.
    fn shade(&mut self, state: &State, shading: usize) {
        self.begin();
        self.clip(state, false);
        // (In a group its colours are taken by perception where nothing is said.)
        let intent = if self.grouped && state.intent == INTENTS[0] { INTENTS[1] } else { state.intent };
        if intent != self.written.intent {
            self.push(format!("/{intent}"));
            self.push("ri");
            self.written.intent = intent;
        }
        if state.fill.1 != self.written.fill.1 {
            let name = self.number_state("ca", state.fill.1);
            self.push(name);
            self.push("gs");
            self.written.fill.1 = state.fill.1;
            self.recolour = true;
        }
        self.overprint(state);
        self.mask(state);
        self.blend(state);
        let i = self.document.shading(shading);
        if !self.used.shadings.contains(&i) {
            self.used.shadings.push(i);
        }
        let name = format!("/Sh{}", i + 1);
        if state.ctm != IDENTITY {
            self.push("q");
            let matrix = state.ctm.map(|v| self.num(v)).join(" ");
            self.push(matrix);
            self.push("cm");
        }
        self.push(name);
        self.push("sh");
        if state.ctm != IDENTITY {
            self.push("Q");
        }
        self.painted = true;
    }

    /// An image on the unit square.
    fn image(&mut self, state: &State, image: usize) {
        self.begin();
        self.clip(state, false);
        if state.intent != self.written.intent {
            self.push(format!("/{}", state.intent));
            self.push("ri");
            self.written.intent = state.intent;
        }
        if state.fill.1 != self.written.fill.1 {
            let name = self.number_state("ca", state.fill.1);
            self.push(name);
            self.push("gs");
            self.written.fill.1 = state.fill.1;
            self.recolour = true;
        }
        self.overprint(state);
        self.mask(state);
        self.blend(state);
        let i = self.document.image(image);
        if !self.used.images.contains(&i) {
            self.used.images.push(i);
        }
        if state.ctm != IDENTITY {
            self.push("q");
            let matrix = state.ctm.map(|v| self.num(v)).join(" ");
            self.push(matrix);
            self.push("cm");
        }
        self.push(format!("/Im{}", self.document.image_name(i)));
        self.push("Do");
        if state.ctm != IDENTITY {
            self.push("Q");
        }
        self.painted = true;
    }

    fn begin(&mut self) {
        if !self.open {
            self.push("q");
            self.open = true;
        }
    }

    fn paint(&mut self, state: &State, path: &[Segment], op: &str) {
        if path.is_empty() {
            return;
        }
        self.begin();
        self.clip(state, false);
        let fills = matches!(op, "f" | "f*" | "B" | "B*");
        let strokes = matches!(op, "S" | "B" | "B*");
        if strokes {
            if state.width != self.written.width {
                self.numbers(&[state.width]);
                self.push("w");
            }
            if state.cap != self.written.cap {
                self.push(state.cap.to_string());
                self.push("J");
            }
            if state.join != self.written.join {
                self.push(state.join.to_string());
                self.push("j");
            }
            if state.miter != self.written.miter {
                self.numbers(&[state.miter]);
                self.push("M");
            }
            if state.dash != self.written.dash {
                if state.dash.0.is_empty() {
                    self.push("[]");
                } else {
                    self.push("[");
                    self.numbers(&state.dash.0);
                    self.push("]");
                }
                self.numbers(&[state.dash.1]);
                self.push("d");
            }
            self.written.width = state.width;
            self.written.cap = state.cap;
            self.written.join = state.join;
            self.written.miter = state.miter;
            self.written.dash = state.dash.clone();
        }
        if state.adjusted != self.written.adjusted {
            let name = self.number_state("SA", state.adjusted as u8 as f64);
            self.push(name);
            self.push("gs");
            self.written.adjusted = state.adjusted;
        }
        if state.intent != self.written.intent {
            self.push(format!("/{}", state.intent));
            self.push("ri");
            self.written.intent = state.intent;
        }
        if fills && (state.fill != self.written.fill || self.recolour) {
            self.recolour = false;
            self.colour(state.fill, false);
        }
        if strokes && state.stroke != self.written.stroke {
            self.colour(state.stroke, true);
        }
        self.overprint(state);
        self.mask(state);
        self.blend(state);
        let split = if op == "S" { pieces(path) } else { vec![path.to_vec()] };
        for path in split.iter().map(|p| transformed(p, &state.ctm)) {
            if strokes && state.ctm != IDENTITY {
                self.push("q");
                let matrix = state.ctm.map(|v| self.num(v)).join(" ");
                self.push(matrix);
                self.push("cm");
                self.path(&untransformed(&path, &state.ctm));
                self.push(op);
                self.push("Q");
            } else {
                self.path(&path);
                self.push(op);
            }
        }
        (self.painted, self.drawn) = (true, true);
    }
}

impl Drawer<'_> {
    /// A painting as fills, where all of it is known.
    fn paint(&mut self, state: &State, path: &[Segment], op: &str) -> Option<()> {
        let mut fills = Vec::new();
        let clip = self.clip(state)?;
        if self.clipped_twice(state) {
            return None;
        }
        let outline = elements(&as_drawn(path, &state.ctm));
        if let (Colour::Pattern(p), "f" | "f*") = (state.fill.0, op) {
            let pattern = &self.resources.patterns[p];
            let shading = self.shading(pattern.shading, pattern.matrix, state)?;
            fills.push(Fill { hair: None, path: outline, even_odd: op.ends_with('*'), clip: clip.clone(), stroke: None, colour: [(state.fill.1 * 255.0).round() as u8; 4], deep: None, gradient: None, shading: Some(shading), whole: None, image: None, layer: None, blend: state.blend });
        } else if matches!(op, "f" | "f*" | "B" | "B*") {
            let Some((colour, deep)) = self.bytes(state.fill, state.intent) else { return None };
            fills.push(Fill { hair: None, path: outline.clone(), even_odd: op.ends_with('*'), clip: clip.clone(), stroke: None, colour, deep, gradient: None, shading: None, whole: None, image: None, layer: None, blend: state.blend });
        }
        if matches!(op, "S" | "B" | "B*") {
            let Some((colour, deep)) = self.bytes(state.stroke, state.intent) else { return None };
            // (Only a similarity keeps one width all round.)
            let [a, b, c, d, ..] = state.ctm;
            let similar = (a * a + b * b - c * c - d * d).abs() <= 1e-12 && (a * c + b * d).abs() <= 1e-12;
            let both = op != "S" && (state.fill.1 != 1.0 || state.stroke.1 != 1.0);
            if !similar || both || state.adjusted || !state.dash.0.is_empty() || pieces(path).len() > 1 {
                return None;
            }
            use crate::cgstroke::{Cap, Join, Style};
            let style = Style { join: [Join::Miter, Join::Round, Join::Bevel][state.join as usize], cap: [Cap::Butt, Cap::Round, Cap::Square][state.cap as usize], miter_limit: state.miter };
            let thin = Some(elements(&as_written(path, &state.ctm)));
            let stroke = Stroke { thin, width: state.width * a.hypot(b), style, mirrored: a * d - b * c < 0.0, plain: state.ctm == IDENTITY, turned: b != 0.0 };
            fills.push(Fill { hair: None, path: elements(&transformed(path, &state.ctm)), even_odd: false, clip: clip.clone(), stroke: Some(stroke), colour, deep, gradient: None, shading: None, whole: None, image: None, layer: None, blend: state.blend });
        }
        self.masked(state, fills)
    }

    /// A gradient this actool draws: in sRGB or grey, or a space like it.
    fn shading(&self, shading: usize, matrix: Matrix, state: &State) -> Option<(Rc<Shading>, Matrix)> {
        let shading = &self.resources.shadings[shading].1;
        let known = match shading.space {
            GRAY | SRGB => true,
            GENERIC => false,
            own => state.intent == INTENTS[0] && self.resources.profiles[own - 2].srgb,
        };
        known.then(|| (shading.clone(), matrix))
    }

    /// The whole canvas: a page that ends inside a pixel doesn't cut a gradient
    /// or an image there.
    fn everything(&self) -> Segment {
        let side = |v: f64| if (v * self.scale - (v * self.scale).round()).abs() < 1e-4 { v } else { v.ceil() + 1.0 };
        Segment::Rect(0.0, 0.0, side(self.size.0), side(self.size.1))
    }

    /// A gradient over the clip.
    fn shade(&mut self, state: &State, shading: usize) -> Option<()> {
        let clip = self.clip(state)?;
        if self.clipped_twice(state) {
            return None;
        }
        let shading = self.shading(shading, state.ctm, state)?;
        let (path, even_odd, rect) = clip.map_or_else(|| (elements(&[self.everything()]), false, true), |c| (c.path, c.even_odd, c.rect));
        self.masked(state, vec![Fill { hair: None, path, even_odd, clip: None, stroke: None, colour: [(state.fill.1 * 255.0).round() as u8; 4], deep: None, gradient: None, shading: Some(shading), whole: Some(Whole { opaque: state.fill.1 == 1.0, rect }), image: None, layer: None, blend: state.blend }])
    }

    /// An image through the clip.
    fn image(&mut self, state: &State, image: usize) -> Option<()> {
        let clip = self.clip(state)?;
        if self.clipped_twice(state) {
            return None;
        }
        let image = &self.resources.images[image].1;
        let known = match image.space {
            GRAY | SRGB => true,
            GENERIC => false,
            own => state.intent == INTENTS[0] && self.resources.profiles[own - 2].srgb,
        };
        if !known || turned(&state.ctm) || image.averaged(&state.ctm) {
            return None;
        }
        // (A JPEG in or through a soft mask wasn't measured.)
        if image.photo.is_some() && (self.apart || state.mask.is_some() || state.intent != INTENTS[0]) {
            return None;
        }
        let image = image.sized(&state.ctm, self.scale)?;
        let (path, even_odd, rect) = clip.map_or_else(|| (elements(&[self.everything()]), false, true), |c| (c.path, c.even_odd, c.rect));
        self.masked(state, vec![Fill { hair: None, path, even_odd, clip: None, stroke: None, colour: [(state.fill.1 * 255.0).round() as u8; 4], deep: None, gradient: None, shading: None, whole: Some(Whole { opaque: false, rect }), image: Some((image, state.ctm)), layer: None, blend: state.blend }])
    }

    /// Fills of a painting, through the state's mask.
    fn masked(&mut self, state: &State, mut fills: Vec<Fill>) -> Option<()> {
        if state.mask.is_some() {
            // (How a masked fill and stroke in one mix isn't known.)
            if fills.len() > 1 {
                return None;
            }
            let mask = self.mask(state)?;
            fills = vec![Fill { layer: Some(Layer { fills, opacity: 255, alpha: 1.0, srgb: true, mask, direct: true }), blend: state.blend, ..apart(Vec::new(), 255, None, None) }];
        }
        self.fills.extend(fills);
        Some(())
    }

    /// The rectangle a state paints through. A group's has what's left around it
    /// out to whole points, which cuts nothing: at a watch's own scale such a
    /// side can be inside a pixel, and is left out (480 pages of ours).
    fn rectangle(&self, state: &State) -> Option<[f64; 4]> {
        let [x, y, w, h] = state.clip_rect?;
        let Some([a, b, c, d]) = state.within.filter(|_| self.scale.fract() != 0.0 && w > 0.0) else { return state.clip_rect };
        let far = 1.0 + self.size.0.max(self.size.1).ceil();
        let (x0, y0) = (if a < x { x.min(0.0) - far } else { x }, if b < y { y.min(0.0) - far } else { y });
        let (x1, y1) = (if c > x + w { (x + w).max(far) + far } else { x + w }, if d > y + h { (y + h).max(far) + far } else { y + h });
        Some([x0, y0, x1 - x0, y1 - y0])
    }

    /// The path a state paints through, where that's one at most.
    fn clip(&self, state: &State) -> Option<Option<Through>> {
        // A clip to the whole page changes nothing, unless the page ends inside
        // a pixel, as it does too at a watch's own scale. (Its size comes in
        // float32.)
        let ((w, h), scale) = (self.size, self.scale);
        let pixels = |v: f64| (v - v.round()).abs() < 1e-4;
        let whole = |[x, y, across, up]: [f64; 4]| x <= 0.0 && y <= 0.0 && x + across >= w - 1e-4 && y + up >= h - 1e-4 && (pixels(w) || x + across > w.ceil()) && (pixels(h) || y + up > h.ceil())
            && (pixels(w * scale) || (x + across) * scale > (w * scale).ceil()) && (pixels(h * scale) || (y + up) * scale > (h * scale).ceil());
        // One clip at most.
        Some(match (state.clip.as_slice(), self.rectangle(state).filter(|r| !whole(*r))) {
            ([], None) => None,
            ([], Some([x, y, w, h])) => Some(Through { path: elements(&[Segment::Rect(x, y, w, h)]), even_odd: false, rect: true, doubt: false, svg: false, element: false, of: 0 }),
            ([c], None) => Some(Through { path: elements(&c.path), even_odd: c.even_odd, rect: false, doubt: false, svg: false, element: false, of: 0 }),
            _ => return None,
        })
    }

    /// A state's soft mask, drawn.
    fn mask(&self, state: &State) -> Option<Option<LayerMask>> {
        let Some((_, mask)) = &state.mask else { return Some(None) };
        // (By luminosity in grey: one in RGB rounds before it's taken. Through a
        // function CoreGraphics leaves parts of some blank, for a reason not
        // found.)
        if mask.transfer.is_some() || mask.luminosity.is_some_and(|s| s != GRAY) || mask.backdrop.iter().any(|v| *v != 0.0) {
            return None;
        }
        let fills = drawn(&mask.placed, self.size, self.scale, self.resources, if mask.luminosity.is_some() { &[GRAY] } else { &[GENERIC] }, true)?;
        // (Other colours' luminosity isn't a mean of their bytes.)
        fn grey(fills: &[Fill]) -> bool {
            fills.iter().all(|f| f.layer.as_ref().map_or(f.colour[0] == f.colour[1] && f.colour[1] == f.colour[2], |l| grey(&l.fills)) && f.shading.as_ref().is_none_or(|(s, _)| s.space == GRAY) && f.image.as_ref().is_none_or(|(i, _)| i.components == 1))
        }
        // (A group through a clip in one by luminosity, at an opacity or through
        // a mask of its own, rounds in a way not found.)
        fn clipped(fills: &[Fill], luminosity: bool) -> bool {
            fills.iter().any(|f| f.layer.as_ref().is_some_and(|l| f.clip.is_some() && !l.direct && (luminosity || l.opacity != 255 || l.mask.is_some()) || clipped(&l.fills, luminosity)))
        }
        if clipped(&fills, mask.luminosity.is_some()) {
            return None;
        }
        if mask.luminosity.is_some() && !grey(&fills) || turned(&mask.matrix) {
            return None;
        }
        let [x0, y0, x1, y1] = mask.bounds;
        let bounds = hull(&transformed(&[Segment::Rect(x0, y0, x1 - x0, y1 - y0)], &mask.matrix))?;
        Some(Some(LayerMask { fills, luminosity: mask.luminosity.is_some(), bounds }))
    }

    fn group(&mut self, state: &State, group: &Group) -> Option<()> {
        // (One in another space takes its colours there and back, or rounds
        // them another way.)
        let own = |i: usize| i > SRGB.max(GRAY) && i != GENERIC && self.resources.profiles.get(i - 2).is_some_and(|p| p.srgb);
        if !self.spaces.contains(&group.space) && !(self.spaces.contains(&SRGB) && own(group.space)) {
            return None;
        }
        let clip = self.clip(state)?;
        if self.clipped_twice(state) {
            return None;
        }
        // (A JPEG in one wasn't measured.)
        if group.items.iter().any(|i| matches!(i, Item::Image(_, n) if self.resources.images[*n].1.photo.is_some())) {
            return None;
        }
        let fills = drawn(&group.items, self.size, self.scale, self.resources, self.spaces, self.apart)?;
        let mask = self.mask(state)?;
        let mut layer = apart(fills, (state.fill.1 * 255.0).round() as u8, mask, clip);
        if let Some(l) = &mut layer.layer {
            (l.alpha, l.srgb) = (state.fill.1, group.space != GENERIC);
        }
        layer.blend = state.blend;
        self.fills.push(layer);
        Some(())
    }

    /// Whether the edge of an earlier clip counts too: painting through a
    /// rectangle after a larger one around it, CoreGraphics multiplies the
    /// two's coverage, though the first was restored away, which shows where it
    /// ends inside a pixel the later one has too. After a painting without a
    /// clip, or through a rectangle not within the first, it doesn't (4,000
    /// pairs of ours, of rectangles and paths). Through a mask, the very same
    /// rectangle counts again too where something was painted through it
    /// without one (25 pages of ours).
    fn clipped_twice(&mut self, state: &State) -> bool {
        let Some(now) = self.rectangle(state) else {
            if state.clip.is_empty() {
                self.through.clear();
            }
            return false;
        };
        if now == [0.0; 4] {
            return false;
        }
        let sides = |[x, y, w, h]: [f64; 4]| [x, y, x + w, y + h];
        // (Give or take the rounding of a side's place.)
        let within = |[a, b, c, d]: [f64; 4], [e, f, g, h]: [f64; 4]| a > e - 1e-6 && b > f - 1e-6 && c < g + 1e-6 && d < h + 1e-6;
        while self.through.last().is_some_and(|(last, _)| !within(sides(now), sides(*last))) {
            self.through.pop();
        }
        if self.through.last().is_none_or(|(last, _)| *last != now) {
            self.through.push((now, false));
        }
        let last = self.through.last_mut().unwrap();
        let again = state.mask.is_some() && last.1;
        last.1 |= state.mask.is_none();
        let between = |v: f64| (v - v.round()).abs() > 1e-4;
        let inside = |v: f64| between(v) || between(v * self.scale);
        let doubt = (state.clip_doubt || again) && sides(now).into_iter().any(inside);
        let around = &self.through[..self.through.len() - 1];
        doubt || around.iter().any(|(r, _)| sides(*r).into_iter().zip(sides(now)).any(|(first, now)| inside(first) && (first - now).abs() < 1.0))
    }

    /// A colour's premultiplied sRGB bytes, where they're known: in single
    /// precision, of 3,000 RGB products near a half and 2,300 opaque ones none
    /// is wrong. Greys go another way there, some a level down, so those are
    /// left out, but for opaque tenths (`0.5 g`), which are right. And the
    /// colour in 16 bits (crate::deep).
    fn bytes(&self, (colour, alpha): (Colour, f64), intent: &str) -> Option<([u8; 4], Option<crate::deep::Colour>)> {
        use crate::deep::Colour as Deep;
        let scaled = |v: f64| f64::from(v.clamp(0.0, 1.0) as f32 * (alpha as f32 * 255.0));
        let byte = |v: f64| (scaled(v) + 0.5).floor() as u8;
        let apart = |v: f64| (scaled(v).fract() - 0.5).abs() > 1e-4;
        let clear = |v: f64| apart(v) || alpha == 1.0 && (v * 10.0 - (v * 10.0).round()).abs() < 1e-9;
        let ([r, g, b], deep) = match colour {
            Colour::Rgb(c) | Colour::Icc(SRGB, _, c) => (c.map(byte), Some(Deep::srgb(c, alpha))),
            Colour::Gray(g) | Colour::Icc(GRAY, _, [g, ..]) if clear(g) => ([byte(g); 3], Some(Deep::srgb([g; 3], alpha))),
            // (Under the absolute intent another white point shifts it.)
            Colour::Icc(i, _, c) if i > SRGB.max(GRAY) && intent == INTENTS[0] => {
                let profile = &self.resources.profiles[i - 2];
                if profile.srgb {
                    if !c.into_iter().all(clear) {
                        return None;
                    }
                    (c.map(byte), None)
                } else if self.apart {
                    // (Not measured in a mask.)
                    return None;
                } else if profile.space.is_none() && profile.ends && (c[0] == 0.0 || c[0] == 1.0 && alpha == 1.0) && (profile.components == 1 || c == [c[0]; 3]) {
                    ([byte(c[0]); 3], Some(Deep::srgb([c[0]; 3], alpha)))
                } else {
                    // (Greys are right too with a product at a half or near
                    // one: 1,280 of Display P3, and translucent white of each
                    // space, whose red or green can be just under 1.)
                    let grey = c == [c[0]; 3];
                    let (c, deep) = profile.space.as_ref()?.colour(c, alpha)?;
                    if !grey && !c.into_iter().all(|v| apart(v) || v == 0.0) {
                        return None;
                    }
                    (c.map(byte), deep)
                }
            }
            Colour::Gray(_) | Colour::Icc(..) | Colour::Cmyk(_) | Colour::Pattern(_) => return None,
        };
        Some(([r, g, b, byte(1.0)], deep))
    }
}

/// `fills` as a layer.
fn apart(fills: Vec<Fill>, opacity: u8, mask: Option<LayerMask>, clip: Option<Through>) -> Fill {
    Fill { hair: None, path: Vec::new(), even_odd: false, clip, stroke: None, colour: [0; 4], deep: None, gradient: None, shading: None, whole: None, image: None, layer: Some(Layer { fills, opacity, alpha: f64::from(opacity) / 255.0, srgb: true, mask, direct: false }), blend: Blend::Normal }
}

/// Items as fills, when every one is of a kind this actool draws.
fn drawn(items: &[Item], size: (f64, f64), scale: f64, resources: &Resources, spaces: &[usize], apart: bool) -> Option<Vec<Fill>> {
    let mut drawer = Drawer { fills: Vec::new(), through: Vec::new(), size, scale, resources, spaces, apart };
    for item in items {
        match item {
            Item::Paint(state, path, op) => drawer.paint(state, path, op)?,
            Item::Group(state, group) => drawer.group(state, group)?,
            Item::Shade(state, shading) => drawer.shade(state, *shading)?,
            Item::Image(state, image) => drawer.image(state, *image)?,
            // (Painting nothing, its clip still counts for those after it.)
            Item::Beside(state, _) => {
                drawer.clipped_twice(state);
            }
        }
    }
    Some(drawer.fills)
}

/// A path in page space as the rasteriser takes it.
fn elements(path: &[Segment]) -> Vec<crate::cgraster::Element> {
    use crate::cgraster::{Element, Point};
    let mut elements = Vec::new();
    for s in path {
        match *s {
            Segment::Move(x, y) => elements.push(Element::Move(Point { x, y })),
            Segment::Line(x, y) => elements.push(Element::Line(Point { x, y })),
            Segment::Curve(c) => elements.push(Element::Cubic(Point { x: c[0], y: c[1] }, Point { x: c[2], y: c[3] }, Point { x: c[4], y: c[5] })),
            Segment::Close => elements.push(Element::Close),
            Segment::Rect(x, y, w, h) => {
                elements.push(Element::Move(Point { x, y }));
                elements.push(Element::Line(Point { x: x + w, y }));
                elements.push(Element::Line(Point { x: x + w, y: y + h }));
                elements.push(Element::Line(Point { x, y: y + h }));
                elements.push(Element::Close);
            }
        }
    }
    elements
}

/// A path through `m` for a thin stroke: a rectangle goes round from the corner
/// it's written from, whatever its sides' signs (the corners of 21 images of ours
/// had other pixels otherwise).
fn as_written(path: &[Segment], m: &Matrix) -> Vec<Segment> {
    let mut out = Vec::new();
    for (i, s) in path.iter().enumerate() {
        let at = |x: f64, y: f64| apply(m, (x, y));
        match *s {
            Segment::Move(..) if matches!(path.get(i + 1), Some(Segment::Rect(..))) => {}
            Segment::Move(x, y) => out.push(Segment::Move(at(x, y).0, at(x, y).1)),
            Segment::Line(x, y) => out.push(Segment::Line(at(x, y).0, at(x, y).1)),
            Segment::Curve(c) => {
                let (a, b, e) = (at(c[0], c[1]), at(c[2], c[3]), at(c[4], c[5]));
                out.push(Segment::Curve([a.0, a.1, b.0, b.1, e.0, e.1]));
            }
            Segment::Close => out.push(Segment::Close),
            Segment::Rect(x, y, w, h) => out.extend(closed([(x, y), (x + w, y), (x + w, y + h), (x, y + h)].map(|p| apply(m, p)))),
        }
    }
    out
}

/// What CoreGraphics strokes one by one for a path: one subpath of lines
/// alone, of over 256 points (the one that closes it counted again), goes in
/// pieces of 127 lines, and then isn't closed (30 paths).
fn pieces(path: &[Segment]) -> Vec<Vec<Segment>> {
    let whole = || vec![path.to_vec()];
    let [Segment::Move(x, y), rest @ ..] = path else { return whole() };
    let mut points = vec![(*x, *y)];
    for (i, s) in rest.iter().enumerate() {
        match s {
            Segment::Line(x, y) => points.push((*x, *y)),
            Segment::Close if i + 1 == rest.len() => points.push(points[0]),
            _ => return whole(),
        }
    }
    if points.len() <= 256 {
        return whole();
    }
    let piece = |from: usize| {
        let points = &points[from..points.len().min(from + 128)];
        points.iter().enumerate().map(|(i, &(x, y))| if i == 0 { Segment::Move(x, y) } else { Segment::Line(x, y) }).collect()
    };
    (0..points.len() - 1).step_by(127).map(piece).collect()
}

/// Whether `m` keeps a rectangle an upright one, the same way round.
fn upright(m: &Matrix) -> bool {
    ((m[1] == 0.0 && m[2] == 0.0) || (m[0] == 0.0 && m[3] == 0.0)) && m[0] * m[3] - m[1] * m[2] > 0.0
}

/// A rectangle as CoreGraphics takes it through matrices: a corner and the
/// two sides from it.
struct Sides {
    corner: (f64, f64),
    sides: [(f64, f64); 2],
}

impl Sides {
    fn new(x: f64, y: f64, w: f64, h: f64) -> Sides {
        Sides { corner: (x, y), sides: [(w, 0.0), (0.0, h)] }
    }

    fn under(&self, m: &Matrix) -> Sides {
        let side = |(x, y): (f64, f64)| (m[0].mul_add(x, m[2] * y), m[1].mul_add(x, m[3] * y));
        Sides { corner: apply(m, self.corner), sides: self.sides.map(side) }
    }

    fn corners(&self) -> [(f64, f64); 4] {
        let ((x, y), [a, b]) = (self.corner, self.sides);
        [(x, y), (x + a.0, y + a.1), (x + (a.0 + b.0), y + (a.1 + b.1)), (x + b.0, y + b.1)]
    }
}

/// A closed path of these corners.
fn closed(corners: [(f64, f64); 4]) -> [Segment; 5] {
    let [a, b, c, d] = corners;
    [Segment::Move(a.0, a.1), Segment::Line(b.0, b.1), Segment::Line(c.0, c.1), Segment::Line(d.0, d.1), Segment::Close]
}

/// Opposite corners of `path` where CoreGraphics takes its lines for a
/// rectangle's: a rectangle of negative width or height, which is four
/// lines, or four lines closed with `h`, begun at any corner either way
/// round and with or without the last line, whose corners are exactly a
/// rectangle's (300 probes; not one with its fifth corner along a side, or
/// of no area). One stays one however a matrix mirrors it.
fn opposite(path: &[Segment]) -> Option<[(f64, f64); 2]> {
    // (A move before a rectangle gives way to it.)
    let path = if let [Segment::Move(..), rest @ ..] = path { if matches!(rest, [Segment::Rect(..), ..]) { rest } else { path } } else { path };
    match *path {
        [Segment::Rect(x, y, w, h)] => ((w < 0.0 || h < 0.0) && w != 0.0 && h != 0.0).then_some([(x, y), (x + w, y + h)]),
        [Segment::Rect(x, y, w, h), Segment::Move(mx, my)] => ((mx, my) == (x, y) && (w < 0.0 || h < 0.0) && w != 0.0 && h != 0.0).then_some([(x, y), (x + w, y + h)]),
        [Segment::Move(ax, ay), Segment::Line(bx, by), Segment::Line(cx, cy), Segment::Line(dx, dy), ref end @ ..] => {
            let closed = match *end {
                [Segment::Close] => true,
                // A last line there, or a move back after it, changes nothing.
                [Segment::Line(x, y), Segment::Close] | [Segment::Close, Segment::Move(x, y)] => (x, y) == (ax, ay),
                _ => false,
            };
            let level = ay == by && bx == cx && cy == dy && dx == ax;
            let turned = ax == bx && by == cy && cx == dx && dy == ay;
            (closed && (level || turned) && ax != cx && ay != cy).then_some([(ax, ay), (cx, cy)])
        }
        _ => None,
    }
}

/// Whether `m` keeps a rectangle's sides along the axes.
fn axes(m: &Matrix) -> bool {
    (m[1] == 0.0 && m[2] == 0.0) || (m[0] == 0.0 && m[3] == 0.0)
}

/// `path` under `m`, as CoreGraphics keeps it. A lone rectangle stays one
/// where `m` keeps it upright the same way round, its size scaled by itself
/// (72,000 numbers), and `opposite`'s where its sides stay along the axes.
/// Another rectangle becomes lines, by its sides where the path begins with
/// it and by its corners elsewhere (9 million numbers).
fn transformed(path: &[Segment], m: &Matrix) -> Vec<Segment> {
    match *path {
        [Segment::Rect(x, y, w, h)] if upright(m) && w >= 0.0 && h >= 0.0 => {
            let Sides { corner: (x, y), sides: [a, b] } = Sides::new(x, y, w, h).under(m);
            let (w, h) = (a.0 + b.0, a.1 + b.1);
            return vec![Segment::Rect(x.min(x + w), y.min(y + h), w.abs(), h.abs())];
        }
        // (One without an area does where what sides it has stay along the
        // axes: 45 probes.)
        [Segment::Rect(x, y, w, h)] if w >= 0.0 && h >= 0.0 && (w == 0.0 || h == 0.0) => {
            let Sides { corner: (x, y), sides: [a, b] } = Sides::new(x, y, w, h).under(m);
            if a.0 * a.1 == 0.0 && b.0 * b.1 == 0.0 {
                let (w, h) = (a.0 + b.0, a.1 + b.1);
                return vec![Segment::Rect(x.min(x + w), y.min(y + h), w.abs(), h.abs())];
            }
        }
        _ => {}
    }
    if let Some([a, b]) = opposite(path).filter(|_| axes(m)) {
        return vec![between(apply(m, a), apply(m, b))];
    }
    let mut out = Vec::new();
    for (i, s) in path.iter().enumerate() {
        match *s {
            // A rectangle takes the place of a move before it, but isn't alone
            // then.
            Segment::Move(..) if matches!(path.get(i + 1), Some(Segment::Rect(..))) => {}
            Segment::Move(x, y) => {
                let (x, y) = apply(m, (x, y));
                out.push(Segment::Move(x, y));
            }
            Segment::Line(x, y) => {
                let (x, y) = apply(m, (x, y));
                out.push(Segment::Line(x, y));
            }
            Segment::Curve(c) => {
                let a = apply(m, (c[0], c[1]));
                let b = apply(m, (c[2], c[3]));
                let e = apply(m, (c[4], c[5]));
                out.push(Segment::Curve([a.0, a.1, b.0, b.1, e.0, e.1]));
            }
            Segment::Close => out.push(Segment::Close),
            Segment::Rect(x, y, w, h) if i == 0 && w >= 0.0 && h >= 0.0 => out.extend(closed(Sides::new(x, y, w, h).under(m).corners())),
            Segment::Rect(x, y, w, h) => out.extend(closed([(x, y), (x + w, y), (x + w, y + h), (x, y + h)].map(|p| apply(m, p)))),
        }
    }
    out
}

/// `path` under `m` as it's filled: `transformed`, but where four lines are kept
/// as a rectangle they are drawn from the corner and the way they were
/// written, which decides about sides near pixels' edges
/// (`cgraster::in_whole_pixels`; seen in the bitmaps of our own PDFs).
fn as_drawn(path: &[Segment], m: &Matrix) -> Vec<Segment> {
    let kept = transformed(path, m);
    let ([Segment::Move(..), Segment::Line(..), ..], [Segment::Rect(x, y, w, h)]) = (path, &kept[..]) else { return kept };
    let on = |v: f64, from: f64, size: f64| if (v - from).abs() <= (v - from - size).abs() { from } else { from + size };
    let at = |a: f64, b: f64| {
        let (a, b) = apply(m, (a, b));
        (on(a, *x, *w), on(b, *y, *h))
    };
    let mut out = Vec::new();
    for s in path {
        match *s {
            Segment::Move(a, b) if out.is_empty() => out.push(Segment::Move(at(a, b).0, at(a, b).1)),
            Segment::Line(a, b) => out.push(Segment::Line(at(a, b).0, at(a, b).1)),
            // (A move after it draws nothing.)
            _ => {}
        }
    }
    out.push(Segment::Close);
    out
}

/// `path` under `m` for a clip, which CoreGraphics takes back to user space
/// and under `m` again (18,000 numbers).
fn clipped(path: &[Segment], m: &Matrix) -> Vec<Segment> {
    if *m == IDENTITY {
        return transformed(path, m);
    }
    let inverse = invert(m);
    if let [Segment::Rect(x, y, w, h)] = *path {
        if w >= 0.0 && h >= 0.0 {
            let corners = Sides::new(x, y, w, h).under(m).under(&inverse).under(m).corners();
            return if upright(m) { vec![between(corners[0], corners[2])] } else { closed(corners).to_vec() };
        }
    }
    let again = |p| apply(m, apply(&inverse, p));
    if let Some([a, b]) = opposite(path).filter(|_| axes(m)) {
        return vec![between(again(apply(m, a)), again(apply(m, b)))];
    }
    let points = |path: Vec<Segment>| {
        path.into_iter().map(|s| match s {
            Segment::Move(x, y) => {
                let (x, y) = again((x, y));
                Segment::Move(x, y)
            }
            Segment::Line(x, y) => {
                let (x, y) = again((x, y));
                Segment::Line(x, y)
            }
            Segment::Curve(c) => {
                let (a, b, e) = (again((c[0], c[1])), again((c[2], c[3])), again((c[4], c[5])));
                Segment::Curve([a.0, a.1, b.0, b.1, e.0, e.1])
            }
            other => other,
        })
    };
    points(transformed(path, m)).collect()
}

/// The ICC profile of a colour space, from the SDKs' toolchain
/// (tools/package-sdks.sh copies them from the Mac that packaged it).
fn profile(space: usize) -> Result<Vec<u8>, String> {
    let developer = std::env::var("DEVELOPER_DIR").unwrap_or_else(|_| "/Applications/Xcode.app/Contents/Developer".into());
    profile_in(std::path::Path::new(&developer), space)
}

/// The same, from the SDKs at `developer`. An archive packaged before
/// tools/package-sdks.sh kept the profile hasn't it, and the error names it.
fn profile_in(developer: &std::path::Path, space: usize) -> Result<Vec<u8>, String> {
    let (name, file) = match space {
        GRAY => ("Generic Gray Gamma 2.2 Profile.icc", "generic_gray_gamma_2_2.icc"),
        GENERIC => ("Generic RGB Profile.icc", "generic_rgb.icc"),
        _ => ("sRGB Profile.icc", "srgb.icc"),
    };
    let path = developer.join("Toolchains/XcodeDefault.xctoolchain/usr/share/colorsync").join(file);
    std::fs::read(&path).map_err(|e| format!("a PDF that needs the Mac's colour profile `{name}`, which this SDK archive lacks: package it again with tools/package-sdks.sh ({}: {e})", path.display()))
}

/// The PDF Xcode stores for a vector set's `data`.
pub fn rewrite(data: &[u8]) -> Result<Vec<u8>, String> {
    let page = read(data)?;
    // (A JPEG kept as it is gets the profile it has itself, if that's whole and
    // for as many colours, and not sRGB. It's drawn as without one.)
    if page.resources.images.iter().any(|(_, i)| i.file.is_some() && i.photo.as_ref().is_some_and(|p| p.profile)) {
        return fail("a JPEG with a colour profile of its own in a PDF is not supported by this actool");
    }
    let pdf = Pdf::new(data.to_vec()).map_err(|e| format!("not a PDF Xcode could read ({e:?})"))?;
    page.write(&info(&pdf)?, &file_id(data, &pdf)?, &profile)
}

/// The two halves of the file's ID in hexadecimal, which CoreGraphics keeps
/// where both are 16 bytes and the file has an Info, though an empty one;
/// zeros otherwise (Cairo's and others' short ones, 2,800 files of the app
/// survey's; 219 of our own with 16 bytes, 69 of them without an Info). Only
/// the file's last trailer counts (15 probes).
fn file_id(data: &[u8], pdf: &Pdf) -> Result<[String; 2], String> {
    use hayro::hayro_syntax::object::{Dict, ObjectIdentifier};
    let zeros = || Ok(["0".repeat(32), "0".repeat(32)]);
    let has = |key: &[u8]| data.windows(key.len()).any(|w| w == key);
    if !has(b"/ID") {
        return zeros();
    }
    let unsure = "a PDF with an ID of this form is not supported by this actool";
    let trailer = last_trailer(data).ok_or(unsure)?;
    if entry(trailer, b"Encrypt").is_some() {
        return fail("an encrypted PDF is not supported by this actool");
    }
    let (Some(id), Some(info)) = (entry(trailer, b"ID"), entry(trailer, b"Info")) else { return zeros() };
    let words: Vec<&[u8]> = info.split(u8::is_ascii_whitespace).filter(|w| !w.is_empty()).collect();
    let number = |w: &[u8]| std::str::from_utf8(w).ok()?.parse::<u32>().ok();
    let known = match words.as_slice() {
        [n, g, b"R"] => {
            let (Some(n), Some(g)) = (number(n), number(g)) else { return fail(unsure) };
            n != 0 && pdf.xref().get::<Dict>(ObjectIdentifier::new(n as u32, g as i32)).is_some()
        }
        _ => info.starts_with(b"<<"),
    };
    let id = id.strip_prefix(b"[").and_then(|id| id.strip_suffix(b"]")).and_then(strings).ok_or(unsure)?;
    match id.as_slice() {
        [a, b] if known && a.len() == 16 && b.len() == 16 => Ok([a, b].map(|h| h.iter().map(|b| format!("{b:02x}")).collect())),
        [_, _] => zeros(),
        _ => fail(unsure),
    }
}

/// The dictionary of the trailer the file's last `startxref` leads to, or of
/// its cross-reference stream.
fn last_trailer(data: &[u8]) -> Option<&[u8]> {
    let find = |from: usize, what: &[u8]| data[from..].windows(what.len()).position(|w| w == what).map(|i| from + i);
    let last = data.windows(9).rposition(|w| w == b"startxref")? + 9;
    let digits: Vec<u8> = data[last..].trim_ascii_start().iter().copied().take_while(u8::is_ascii_digit).collect();
    let at: usize = std::str::from_utf8(&digits).ok()?.parse().ok()?;
    let at = at + data.get(at..)?.iter().take_while(|c| c.is_ascii_whitespace()).count();
    let from = if data[at..].starts_with(b"xref") { find(at, b"trailer")? } else { find(at, b" obj").filter(|i| i - at < 20)? };
    let start = find(from, b"<<").filter(|i| i - from < 20)?;
    Some(&data[start..composite(data, start)?])
}

/// The value of a dictionary's entry, as the file has it.
fn entry<'a>(dict: &'a [u8], key: &[u8]) -> Option<&'a [u8]> {
    let mut i = 2;
    while i < dict.len() {
        if dict[i] != b'/' {
            i += 1;
            continue;
        }
        let end = |i: usize| i + dict[i..].iter().take_while(|c| !c.is_ascii_whitespace() && !b"()<>[]{}/%".contains(c)).count();
        let name = &dict[i + 1..end(i + 1)];
        i += 1 + name.len();
        i += dict[i..].iter().take_while(|c| c.is_ascii_whitespace()).count();
        let start = i;
        i = match *dict.get(i)? {
            b'/' => end(i + 1),
            b'(' | b'[' | b'<' => composite(dict, i)?,
            _ => i + dict[i..].iter().take_while(|c| !b"()<>[]{}/%".contains(c)).count(),
        };
        if name == key {
            return Some(dict[start..i].trim_ascii());
        }
    }
    None
}

/// The strings an array holds, when that's all.
fn strings(mut data: &[u8]) -> Option<Vec<Vec<u8>>> {
    let mut out = Vec::new();
    loop {
        data = data.trim_ascii_start();
        let end = match data.first() {
            None => return Some(out),
            Some(b'(' | b'<') => composite(data, 0)?,
            _ => return None,
        };
        let inside = &data[1..end - 1];
        out.push(if data[0] == b'<' {
            let digits: Vec<u8> = inside.iter().filter(|c| !c.is_ascii_whitespace()).map(|c| (*c as char).to_digit(16).map(|d| d as u8)).collect::<Option<_>>()?;
            digits.chunks(2).map(|c| c[0] << 4 | c.get(1).unwrap_or(&0)).collect()
        } else {
            let mut bytes = Vec::new();
            let mut i = 0;
            while i < inside.len() {
                if inside[i] != b'\\' {
                    bytes.push(inside[i]);
                    i += 1;
                    continue;
                }
                let octal = inside[i + 1..].iter().take(3).take_while(|c| (b'0'..=b'7').contains(c)).count();
                if octal > 0 {
                    bytes.push(inside[i + 1..i + 1 + octal].iter().fold(0u32, |n, c| n * 8 + (c - b'0') as u32) as u8);
                    i += 1 + octal;
                    continue;
                }
                bytes.push(match inside.get(i + 1)? {
                    b'n' => b'\n',
                    b'r' => b'\r',
                    b't' => b'\t',
                    b'b' => 8,
                    b'f' => 12,
                    // The end of a line, which goes: not met with.
                    b'\r' | b'\n' => return None,
                    c => *c,
                });
                i += 2;
            }
            bytes
        });
        data = &data[end..];
    }
}

/// The Info dictionary's entries CoreGraphics keeps (19 probes): the
/// producer as it is, and the creation date in UTC, as both dates. Every
/// other entry is left out.
fn info(pdf: &Pdf) -> Result<Vec<String>, String> {
    use hayro::hayro_syntax::object::Object;
    let meta = pdf.metadata();
    let mut out = Vec::new();
    if let Some(p) = meta.producer.as_deref().filter(|p| !p.is_empty()) {
        // UTF-16 is written as the plain characters it holds.
        let p = match p.strip_prefix(b"\xfe\xff") {
            Some(w) if w.len() % 2 == 0 && w.chunks(2).all(|c| c[0] == 0) => w.chunks(2).map(|c| c[1]).collect(),
            _ => p.to_vec(),
        };
        if p.is_empty() || !p.iter().all(|c| (b' '..=b'~').contains(c)) {
            return fail("a PDF whose producer holds other than plain ASCII is not supported by this actool");
        }
        out.push("/Producer".into());
        let escaped = p.iter().flat_map(|c| if b"()\\".contains(c) { vec![b'\\', *c] } else { vec![*c] }).collect();
        out.push(format!("({})", String::from_utf8(escaped).expect("ASCII")));
    }
    match (&meta.creation_date, &meta.modification_date) {
        // (A modification date alone is left out; four files.)
        (None, _) => {}
        (Some(d), _) => {
            let days = days_from_civil(d.year as i64, d.month as i64, d.day as i64);
            // The offset's minutes have its hours' sign. One without its last
            // `'`, as Cairo writes it, doesn't count.
            let (mut hours, mut minutes) = (d.utc_offset_hour as i64, d.utc_offset_minute as i64);
            if (hours, minutes) != (0, 0) {
                let raw: Vec<Vec<u8>> = pdf
                    .objects()
                    .into_iter()
                    .filter_map(|o| match o {
                        Object::Dict(d) => d.get::<hayro::hayro_syntax::object::String>(b"CreationDate").map(|s| s.as_bytes().to_vec()),
                        _ => None,
                    })
                    .collect();
                match raw.as_slice() {
                    [first, rest @ ..] if rest.iter().all(|r| r == first) => {
                        if !first.ends_with(b"'") {
                            (hours, minutes) = (0, 0);
                        }
                    }
                    _ => return fail("a PDF date of this form is not supported by this actool"),
                }
            }
            if hours == 0 && minutes != 0 {
                return fail("a PDF date under an hour from UTC is not supported by this actool");
            }
            let offset = hours * 60 + if hours < 0 { -minutes } else { minutes };
            let seconds = days * 86400 + d.hour as i64 * 3600 + d.minute as i64 * 60 + d.second as i64 - offset * 60;
            let (y, m, day) = civil_from_days(seconds.div_euclid(86400));
            let t = seconds.rem_euclid(86400);
            let date = format!("(D:{y:04}{m:02}{day:02}{:02}{:02}{:02}Z00'00')", t / 3600, t / 60 % 60, t % 60);
            out.extend(["/CreationDate".into(), date.clone(), "/ModDate".into(), date]);
        }
    }
    Ok(out)
}

/// The days from 1970-01-01 to a date of the Gregorian calendar.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468
}

/// The date that many days from 1970-01-01.
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + if m <= 2 { 1 } else { 0 }, m, doy - (153 * mp + 2) / 5 + 1)
}

/// Whether some of a PDF's layers may be hidden: its default configuration
/// turns some off, or names a state or usage of its own.
fn hides_layers(pdf: &Pdf) -> bool {
    use hayro::hayro_syntax::object::{Array, Dict};
    let xref = pdf.xref();
    let Some(root) = xref.get::<Dict<'_>>(xref.root_id()) else { return true };
    let Some(layers) = root.get::<Dict<'_>>(b"OCProperties") else { return false };
    let Some(config) = layers.get::<Dict<'_>>(b"D") else { return true };
    let off = config.contains_key(b"OFF") && config.get::<Array<'_>>(b"OFF").is_none_or(|a| a.raw_iter().next().is_some());
    off || config.contains_key(b"BaseState") || config.contains_key(b"AS")
}

/// The page of `data` as fills this actool draws as CoreGraphics does at a
/// scale, when that's all it holds, and its height; None otherwise.
pub fn fills(data: &[u8], scale: f64) -> Option<(Vec<Fill>, f64)> {
    let page = read(data).ok()?;
    // (What can't be written isn't drawn either.)
    page.write(&[], &[String::new(), String::new()], &|_| Ok(Vec::new())).ok()?;
    if page.beside {
        return None;
    }
    Some((drawn(&page.items, page.size, scale, &page.resources, &[SRGB, GENERIC], false)?, page.size.1))
}

/// Whether Xcode looks for colours outside sRGB in what `data`'s page paints:
/// where a profile of a wide gamut is listed as a colour space, of the page's,
/// of a form's or of an image's, painted with or not, or as the output intent's.
/// In an indexed space, a separation, a shading, a tiling pattern, a soft mask or
/// a group's space it doesn't count (40 pages of ours, one a place). None where
/// that isn't known.
pub fn lists_wide(data: &[u8]) -> Option<bool> {
    use hayro::hayro_syntax::object::{Array, Dict, Name, Object, Stream};
    use hayro::hayro_syntax::page::Resources;
    fn profile(stream: &Stream<'_>) -> Option<bool> {
        match stream.dict().get::<i64>(b"N")? {
            1 => Some(false),
            3 => crate::colour::wide_gamut(&crate::colour::colorants(&stream.decoded().ok()?)?),
            _ => None,
        }
    }
    fn space(space: Object<'_>) -> Option<bool> {
        let Object::Array(a) = space else { return matches!(space, Object::Name(_)).then_some(false) };
        let mut parts = a.flex_iter();
        match parts.next::<Name>()?.as_ref() {
            b"ICCBased" => profile(&parts.next::<Stream>()?),
            b"Lab" => Some(true),
            b"Indexed" | b"Separation" | b"DeviceN" | b"Pattern" | b"CalRGB" | b"CalGray" => Some(false),
            _ => None,
        }
    }
    // (One place with a wide one is enough.)
    let mut found = Some(false);
    let mut add = |one: Option<bool>| found = if found == Some(true) || one == Some(true) { Some(true) } else { found.and(one) };
    let pdf = Pdf::new(data.to_vec()).ok()?;
    let page = pdf.pages().first()?;
    let listed = |r: &Resources<'_>| r.color_spaces.keys().map(|k| r.color_spaces.get::<Object>(k).and_then(space)).collect::<Vec<_>>();
    let resources = page.resources();
    listed(resources).into_iter().for_each(&mut add);
    for key in resources.x_objects.keys() {
        let Some(x) = resources.x_objects.get::<Stream>(key) else {
            add(None);
            continue;
        };
        if x.dict().get::<Name>(b"Subtype").is_some_and(|n| n.as_ref() == b"Image") {
            add(x.dict().get::<Object>(b"ColorSpace").map_or(Some(false), space));
        } else if let Some(own) = x.dict().get::<Dict>(b"Resources").map(Resources::new) {
            listed(&own).into_iter().for_each(&mut add);
            // (One in another isn't measured.)
            for inner in own.x_objects.keys().filter_map(|k| own.x_objects.get::<Stream>(k)) {
                let one = inner.dict().get::<Object>(b"ColorSpace").map_or(Some(false), space);
                let more = inner.dict().get::<Dict>(b"Resources").map(Resources::new).is_some_and(|r| r.color_spaces.keys().next().is_some() || r.x_objects.keys().next().is_some());
                add(one.filter(|one| !one && !more));
            }
        }
    }
    let xref = pdf.xref();
    if let Some(intents) = xref.get::<Dict<'_>>(xref.root_id()).and_then(|root| root.get::<Array<'_>>(b"OutputIntents")) {
        for intent in intents.iter::<Dict<'_>>() {
            add(intent.get::<Stream<'_>>(b"DestOutputProfile").map_or(Some(false), |s| profile(&s)));
        }
    }
    found
}

/// A page's media box as its file has it (hayro's is in float32).
fn media_box(page: &hayro::hayro_syntax::object::Dict) -> Option<[f64; 4]> {
    use hayro::hayro_syntax::object::{Array, Dict};
    let mut node = page.clone();
    for _ in 0..32 {
        if let Some(a) = node.get::<Array>(b"MediaBox") {
            // (Read as the content's numbers are.)
            return match tokens(a.data()).ok()?.as_slice() {
                [Token::Array(v)] | [Token::Number(_), Token::Array(v)] => v.clone().try_into().ok(),
                all => all.iter().map(|t| if let Token::Number(n) = t { Some(*n) } else { None }).collect::<Option<Vec<_>>>()?.try_into().ok(),
            };
        }
        node = node.get::<Dict>(b"Parent")?;
    }
    None
}

/// The page of `data`.
struct Page {
    items: Vec<Item>,
    size: (f64, f64),
    resources: Resources,
    /// Whether a group isn't kept that shares pixels with what's left of the
    /// canvas: CoreGraphics leaves a trace of some there.
    beside: bool,
}

/// Reads the page of `data`.
fn read(data: &[u8]) -> Result<Page, String> {
    let pdf = Pdf::new(data.to_vec()).map_err(|e| format!("not a PDF Xcode could read ({e:?})"))?;
    let pages = pdf.pages();
    let [page] = pages.as_ref() else {
        return fail("a PDF of other than one page");
    };
    let media = page.media_box();
    let size = match media_box(page.raw()) {
        Some([0.0, 0.0, w, h]) if w as f32 == media.x1 as f32 && h as f32 == media.y1 as f32 => (w, h),
        _ => (media.x1, media.y1),
    };
    let crop = page.crop_box();
    if media.x0 != 0.0 || media.y0 != 0.0 || (crop.x0, crop.y0, crop.x1, crop.y1) != (media.x0, media.y0, media.x1, media.y1) {
        return fail("a PDF page whose media box isn't at the origin, or with a crop box of its own, is not supported by this actool");
    }
    let turned = |key: &[u8], none: f64| page.raw().contains_key(key) && page.raw().get::<f64>(key) != Some(none);
    if !matches!(page.rotation(), hayro::hayro_syntax::page::Rotation::None) || turned(b"Rotate", 0.0) || turned(b"UserUnit", 1.0) {
        return fail("a rotated or scaled PDF page is not supported by this actool");
    }
    let content = page.page_stream().ok_or("a PDF page without content")?;
    let resources = page.resources();

    let start = || Reader { pdf: &pdf, resources: Resources::default(), numbers: 0, depth: 0, size, space: GENERIC, moved: false, inner: false, beside: false, names_blend: false, base: IDENTITY, stream: 0, streams: 0, again: false };
    let mut reader = start();
    let mut items = reader.replay(content, resources, State::initial())?;
    if items.iter().all(|i| i.state().blend == Blend::Normal) {
        // (CoreGraphics makes a group of such a page too, in the one of ours.)
        if reader.names_blend {
            return fail("a PDF page whose resources have a blend mode that it doesn't paint with is not supported by this actool");
        }
    } else {
        if size.0.fract() != 0.0 || size.1.fract() != 0.0 {
            return fail("a blend mode on a PDF page of other than whole points is not supported by this actool");
        }
        // All of a page with something blended on it goes into a group.
        let page = [Segment::Rect(0.0, 0.0, size.0, size.1)];
        let clip = Clip { path: page.to_vec(), even_odd: false };
        reader = Reader { inner: true, ..start() };
        let state = State { clip_rect: Some([0.0, 0.0, size.0, size.1]), clip_number: reader.number(), made: vec![clip], ..State::initial() };
        items = reader.replay(content, resources, state)?;
        reader.leave_out(&mut items);
        if let Some(bounds) = bounds(&items) {
            items = vec![Item::Group(State::initial(), Rc::new(Group { items, space: GENERIC, bounds }))];
        }
    }
    Ok(Page { items, size, beside: reader.beside, resources: reader.resources })
}

/// A form of a page's.
struct FormSource<'a> {
    content: Vec<u8>,
    resources: hayro::hayro_syntax::page::Resources<'a>,
    matrix: Matrix,
    /// As a rectangle.
    bounds: [f64; 4],
    /// The colour space of its transparency group; None if it isn't one.
    group: Option<usize>,
}

/// The numbers of a dictionary's array, read as the content's are.
pub fn numbers_of(dict: &Dict, key: &[u8]) -> Option<Vec<f64>> {
    match tokens(dict.get::<Array>(key)?.data()).ok()?.as_slice() {
        [Token::Array(v)] => Some(v.clone()),
        all => all.iter().map(|t| if let Token::Number(n) = t { Some(*n) } else { None }).collect(),
    }
}

/// What reads a page and the forms and masks in it.
struct Reader<'a> {
    pdf: &'a Pdf,
    resources: Resources,
    /// How many clips and masks there have been.
    numbers: usize,
    /// How many forms and masks this is in.
    depth: usize,
    size: (f64, f64),
    /// The colour space of the group or mask this is in, for one in it that
    /// says none.
    space: usize,
    /// Whether a form this is in is under a transform.
    moved: bool,
    /// `Page`'s.
    beside: bool,
    /// Whether the page's resources, or those of a form in it that isn't a
    /// group, have a blend mode.
    names_blend: bool,
    /// Whether this is in a group or a mask, which know no page.
    inner: bool,
    /// What takes the gradients painted with to the page's space: the CTM the
    /// page, a form that isn't a group, or a mask began with.
    base: Matrix,
    /// Which content stream this is in, another each time a form is painted,
    /// and how many there have been.
    stream: usize,
    streams: usize,
    /// Whether this reads a soft mask again, for its place on the page.
    again: bool,
}

impl Reader<'_> {
    fn number(&mut self) -> usize {
        self.numbers += 1;
        self.numbers
    }

    /// The profiles a page has for the Device spaces, grey's and RGB's.
    fn defaults(&mut self, resources: &hayro::hayro_syntax::page::Resources) -> Result<[Option<usize>; 2], String> {
        let mut found = [None; 2];
        for (i, (name, components)) in [(&b"DefaultGray"[..], 1), (b"DefaultRGB", 3), (b"DefaultCMYK", 4)].into_iter().enumerate() {
            let Some(space) = resources.get_color_space(&Name::new_unescaped(name)) else { continue };
            match own_space(space) {
                Some((profile, n)) if n == components && self.depth == 0 => found[i] = Some(self.resources.profile(&profile, n)?),
                _ => return fail("a PDF with a default colour space of this kind is not supported by this actool"),
            }
        }
        Ok(found)
    }

    /// The number of a shading.
    fn shading(&mut self, dict: &Dict) -> Result<usize, String> {
        let source = Source::of(dict);
        if let Some(i) = self.resources.shadings.iter().position(|(s, _)| *s == source) {
            return Ok(i);
        }
        let space = match dict.get::<Object>(b"ColorSpace") {
            Some(Object::Name(n)) if n.as_ref() == b"DeviceGray" => (GRAY, 1),
            Some(Object::Name(n)) if n.as_ref() == b"DeviceRGB" => (SRGB, 3),
            space => {
                let (profile, n) = space.and_then(own_space).ok_or("a gradient in this colour space in a PDF is not supported by this actool")?;
                (self.resources.profile(&profile, n)?, n)
            }
        };
        self.resources.shadings.push((source, Rc::new(Shading::read(dict, space)?)));
        Ok(self.resources.shadings.len() - 1)
    }

    /// A state to paint with: a gradient set outside the form it's painted in
    /// has its place from that form.
    fn placed(&mut self, state: &State) -> Result<State, String> {
        let mut state = state.clone();
        for colour in [&mut state.fill.0, &mut state.stroke.0] {
            let Colour::Pattern(i) = colour else { continue };
            let Some(p) = self.resources.patterns.get(*i).filter(|p| p.base != self.base) else { continue };
            let (source, stream, own, shading) = (p.source, p.stream, p.own, p.shading);
            *i = self.based(source, stream, own, shading)?;
        }
        Ok(state)
    }

    /// The number of a pattern, of the content stream `stream`, painted here.
    /// (One that several streams name, or a form run again, is mostly written
    /// anew for each, but not always: 27 of 2,000 pages of ours had it another
    /// way, and which ones wasn't found.)
    fn based(&mut self, source: Source, stream: usize, own: Matrix, shading: usize) -> Result<usize, String> {
        let patterns = &mut self.resources.patterns;
        // (A soft mask's second reading, for its place on the page, isn't one
        // more use.)
        let stream = if self.again { usize::MAX } else { stream };
        if self.again || patterns.iter().any(|p| p.source == source && p.stream == usize::MAX) {
            if let Some(i) = patterns.iter().position(|p| p.source == source && p.stream == stream && p.base == self.base) {
                return Ok(i);
            }
        }
        if let Some(i) = patterns.iter().position(|p| !self.again && p.source == source && p.stream != usize::MAX) {
            if patterns[i].stream != stream || patterns[i].base != self.base {
                return fail("a gradient several forms of a PDF use is not supported by this actool");
            }
            return Ok(i);
        }
        patterns.push(Pattern { source, stream, own, base: self.base, matrix: multiply(&own, &self.base), shading });
        Ok(patterns.len() - 1)
    }

    /// The number of a pattern the content names.
    fn pattern(&mut self, object: Object) -> Result<usize, String> {
        let tiles = "a PDF with a tiling pattern is not supported by this actool";
        let Object::Dict(dict) = object else { return fail(tiles) };
        if dict.get::<i64>(b"PatternType") != Some(2) || dict.keys().any(|k| !["Type", "PatternType", "Matrix", "Shading"].contains(&k.as_str())) {
            return fail(tiles);
        }
        let source = Source::of(&dict);
        let odd = "a gradient of this kind in a PDF is not supported by this actool";
        let own: Matrix = if dict.contains_key(b"Matrix") { numbers_of(&dict, b"Matrix").and_then(|m| m.try_into().ok()).ok_or(odd)? } else { IDENTITY };
        let matrix = multiply(&own, &self.base);
        let [a, b, c, d, ..] = matrix;
        if !((a * d - b * c).abs() > 1e-9 * a.hypot(b) * c.hypot(d)) {
            return fail(odd);
        }
        let shading = match dict.get::<Object>(b"Shading") {
            Some(Object::Dict(s)) => self.shading(&s)?,
            _ => return fail(odd),
        };
        self.based(source, self.stream, own, shading)
    }

    /// The number of an image: of 8 bits a component, in grey or RGB.
    fn image(&mut self, image: &Stream, default_gray: Option<usize>, default_rgb: Option<usize>) -> Result<usize, String> {
        let dict = image.dict();
        let source = Source::of(dict);
        if let Some(i) = self.resources.images.iter().position(|(s, _)| *s == source) {
            return Ok(i);
        }
        let (width, height, mut data, interpolate, photo) = samples(image, &["SMask", "ColorSpace"])?;
        let odd = "an image in a colour space of this kind in a PDF is not supported by this actool";
        let (space, components) = match dict.get::<Object>(b"ColorSpace") {
            Some(Object::Name(n)) if n.as_ref() == b"DeviceGray" => (default_gray.unwrap_or(GRAY), 1),
            Some(Object::Name(n)) if n.as_ref() == b"DeviceRGB" => (default_rgb.unwrap_or(SRGB), 3),
            Some(space @ Object::Array(_)) => {
                let (profile, n) = own_space(space).ok_or(odd)?;
                (self.resources.profile(&profile, n)?, n)
            }
            _ => return fail(odd),
        };
        // (A JPEG's colours were measured in the Device spaces and in sRGB.)
        let named = matches!(dict.get::<Object>(b"ColorSpace"), Some(Object::Name(_)));
        let srgb = match space {
            GRAY => named,
            SRGB => true,
            GENERIC => false,
            own => self.resources.profiles[own - 2].srgb,
        };
        if photo.is_some() && (interpolate || !srgb || named && (default_gray.is_some() || default_rgb.is_some())) {
            return fail("a JPEG of this kind in a PDF is not supported by this actool");
        }
        let mut mask = match dict.get::<Stream>(b"SMask") {
            Some(mask) => {
                let (w, h, data, interpolate, photo) = samples(&mask, &["ColorSpace"])?;
                if photo.is_some() || (w, h) != (width, height) || data.len() != w * h || mask.dict().get::<Name>(b"ColorSpace").is_none_or(|n| n.as_ref() != b"DeviceGray") {
                    return fail("an image's mask of this kind in a PDF is not supported by this actool");
                }
                Some(crate::pdfimage::Mask { data, interpolate })
            }
            None if dict.contains_key(b"SMask") => return fail("an image's mask of this kind in a PDF is not supported by this actool"),
            None => None,
        };
        if data.len() != width * height * components {
            return fail("an image in a PDF with other than its size's bytes is not supported by this actool");
        }
        // A JPEG is stored as it is without a mask, and in grey always. Its
        // colours go through the mask, and one that hides nothing is dropped.
        let mut file = photo.is_some().then(|| image.raw_data().to_vec());
        if photo.is_some() && components == 3 {
            if let Some(m) = &mask {
                crate::photo::through(&mut data, &m.data, components);
                file = None;
            }
            mask = mask.filter(|m| m.data.iter().any(|a| *a != 255));
        }
        // One like it, with a mask like its own, is the same one.
        let image = crate::pdfimage::Image { width, height, space, components, data, interpolate, mask, hidden: photo.is_some().then_some(crate::pdfimage::HIDDEN), photo, file };
        if let Some(i) = self.resources.images.iter().position(|(_, i)| **i == image) {
            return Ok(i);
        }
        self.resources.images.push((source, Rc::new(image)));
        Ok(self.resources.images.len() - 1)
    }

    /// A form, and the space of its group.
    fn form<'b>(&mut self, form: &Stream<'b>) -> Result<FormSource<'b>, String> {
        let dict = form.dict();
        for key in dict.keys() {
            if !["Type", "Subtype", "FormType", "BBox", "Matrix", "Resources", "Group", "Length", "Filter", "DecodeParms", "Name"].contains(&key.as_str()) {
                return fail(format!("the key {} of a form in a PDF is not supported by this actool", key.as_str()));
            }
        }
        if self.depth > 8 {
            return fail("a PDF with forms this deep is not supported by this actool");
        }
        let odd = "a form of this kind in a PDF is not supported by this actool";
        let b: [f64; 4] = numbers_of(dict, b"BBox").and_then(|b| b.try_into().ok()).ok_or(odd)?;
        let matrix = if dict.contains_key(b"Matrix") { numbers_of(dict, b"Matrix").and_then(|m| m.try_into().ok()).ok_or(odd)? } else { IDENTITY };
        let resources = dict.get::<Dict>(b"Resources").ok_or("a form without resources of its own in a PDF is not supported by this actool")?;
        let group = if dict.contains_key(b"Group") {
            let group = dict.get::<Dict>(b"Group").ok_or(odd)?;
            if group.get::<Name>(b"S").is_none_or(|s| s.as_ref() != b"Transparency") {
                return fail(odd);
            }
            Some(match group.get::<Object>(b"CS") {
                None if !group.contains_key(b"CS") => self.space,
                Some(Object::Name(n)) => match n.as_ref() {
                    b"DeviceGray" => GRAY,
                    b"DeviceRGB" => SRGB,
                    b"DeviceCMYK" => DEVICE_CMYK,
                    _ => return fail(odd),
                },
                Some(space) => {
                    let (profile, n) = own_space(space).ok_or(odd)?;
                    self.resources.profile(&profile, n)?
                }
                None => return fail(odd),
            })
        } else {
            None
        };
        let bounds = [b[0].min(b[2]), b[1].min(b[3]), (b[2] - b[0]).abs(), (b[3] - b[1]).abs()];
        Ok(FormSource { content: form.decoded().map_err(|_| odd)?.into_owned(), resources: hayro::hayro_syntax::page::Resources::new(resources), matrix, bounds, group })
    }

    /// A form's items, painted under `state`: its matrix, then a clip to its
    /// box.
    fn inside(&mut self, form: &FormSource, mut state: State, boxed: bool) -> Result<Vec<Item>, String> {
        let moved = self.moved;
        self.moved |= state.ctm != IDENTITY || form.matrix != IDENTITY;
        state.ctm = multiply(&form.matrix, &state.ctm);
        state.turned |= turned(&state.ctm);
        if boxed {
            clip_to_box(&mut state, form.bounds, self.number())?;
        }
        self.depth += 1;
        self.streams += 1;
        let base = if form.group.is_none() { state.ctm } else { self.base };
        let outer = (std::mem::replace(&mut self.base, base), std::mem::replace(&mut self.stream, self.streams));
        let items = self.replay(&form.content, &form.resources, state);
        (self.base, self.stream) = outer;
        self.depth -= 1;
        self.moved = moved;
        items
    }

    /// What `Do` paints.
    fn paint_form(&mut self, form: &FormSource, state: &State) -> Result<Vec<Item>, String> {
        // What the page and the clips around it leave, and then its own box.
        let mut left = if self.inner { [-1e9, -1e9, 1e9, 1e9] } else { [0.0, 0.0, self.size.0, self.size.1] };
        for clip in &state.clips() {
            left = common(left, sized(hull(&clip.path).unwrap_or([0.0; 4])));
        }
        let [x, y, w, h] = form.bounds;
        let matrix = multiply(&form.matrix, &state.ctm);
        let own = hull(&transformed(&[Segment::Rect(x, y, w, h)], &matrix)).expect("a box has corners");
        let around = sized(common(left, sized(own)));
        if around[0] >= around[2] || around[1] >= around[3] {
            self.beside |= form.group.is_some() && shared(around);
            return Ok(Vec::new());
        }
        let Some(space) = form.group else {
            if state.blend != Blend::Normal {
                return fail("a form blended without a group in a PDF is not supported by this actool");
            }
            return self.inside(form, state.clone(), true);
        };
        let mut inner = state.clone();
        inner.fill.1 = 1.0;
        inner.stroke.1 = 1.0;
        inner.alphas = (1.0, 1.0);
        inner.mask = None;
        inner.blend = Blend::Normal;
        // A side a last bit beside a whole point may be taken out to the next or
        // not where things are turned: the box's, or a clip's.
        let beside = |v: f64| (v - v.round()).abs() < 1e-9;
        let decides = |b: &[f64; 4], i: usize| beside(b[i]) && (around[i] - b[i]).abs() < 1e-9;
        let clips = state.clips();
        let paths = clips.iter().filter(|c| !matches!(c.path[..], [Segment::Rect(..)])).filter_map(|c| hull(&c.path));
        if turned(&matrix) && (0..4).any(|i| decides(&own, i))
            || state.turned && paths.into_iter().any(|b| (0..4).any(|i| decides(&b, i) && (b[i] != b[i].round() || around[i] != around[i].round() || i > 1 && (b[i - 2] * 1024.0).fract() != 0.0)))
        {
            return fail("a form in a PDF whose box ends all but on a whole point is not supported by this actool");
        }
        // Of the clips around it, it has the box of what's left, out to whole
        // points.
        let [x0, y0, x1, y1] = [around[0].floor(), around[1].floor(), around[2].ceil(), around[3].ceil()];
        inner.clip = Vec::new();
        inner.clip_rect = Some([x0, y0, x1 - x0, y1 - y0]);
        inner.clip_doubt = false;
        inner.clip_number = self.number();
        inner.within = None;
        inner.made = vec![Clip { path: vec![Segment::Rect(x0, y0, x1 - x0, y1 - y0)], even_odd: false }];
        let outer = (std::mem::replace(&mut self.space, space), std::mem::replace(&mut self.inner, true));
        let items = self.inside(form, inner, true);
        (self.space, self.inner) = outer;
        let mut items = items?;
        self.leave_out(&mut items);
        Ok(match bounds(&items) {
            // (One wholly beside what's left isn't painted.)
            Some(b) if { let c = common(b, left); c[0] >= c[2] || c[1] >= c[3] } => {
                self.beside |= shared(common(b, left));
                vec![Item::Beside(state.clone(), Some(b))]
            }
            Some(bounds) => vec![Item::Group(state.clone(), Rc::new(Group { items, space, bounds }))],
            None => vec![Item::Beside(state.clone(), None)],
        })
    }

    /// Of a group's items, what's wholly beside its box and the clips in it
    /// isn't kept.
    fn leave_out(&mut self, items: &mut [Item]) {
        for item in items {
            if bounds(std::slice::from_ref(item)).is_none() {
                // (An image or a path is painted on the pixels it shares with
                // its clip, though, in a way not known here.)
                let mut alone = item.clone();
                let own = match &mut alone {
                    Item::Image(state, _) => hull(&transformed(&UNIT_SQUARE, &state.ctm)),
                    Item::Paint(state, ..) => {
                        state.within = None;
                        bounds(std::slice::from_ref(&alone))
                    }
                    _ => None,
                };
                if let Some(mut left) = own {
                    for clip in &item.state().clips() {
                        left = common(left, sized(hull(&clip.path).unwrap_or([0.0; 4])));
                    }
                    self.beside |= shared(left);
                }
                *item = Item::Beside(item.state().clone(), None);
            }
        }
    }

    /// The soft mask of an ExtGState.
    fn soft_mask(&mut self, dict: &Dict, state: &State) -> Result<Mask, String> {
        let odd = "a soft mask of this kind in a PDF is not supported by this actool";
        if dict.keys().any(|k| !["Type", "S", "G", "BC", "TR"].contains(&k.as_str())) {
            return fail(odd);
        }
        let form = self.form(&dict.get::<Stream>(b"G").ok_or(odd)?)?;
        let luminosity = match (dict.get::<Name>(b"S").ok_or(odd)?.as_ref(), form.group) {
            (b"Alpha", Some(_)) => None,
            (b"Luminosity", Some(space)) if space != GENERIC && space != DEVICE_CMYK => Some(space),
            _ => return fail(odd),
        };
        let components = luminosity.map_or(0, |s| match s {
            GRAY => 1,
            SRGB => 3,
            own => self.resources.profiles[own - 2].components,
        });
        let backdrop = if luminosity.is_some() && dict.contains_key(b"BC") { numbers_of(dict, b"BC").filter(|b| b.len() == components).ok_or(odd)? } else { vec![0.0; components] };
        let transfer = match dict.get::<Object>(b"TR") {
            None if !dict.contains_key(b"TR") => None,
            Some(Object::Name(n)) if n.as_ref() == b"Identity" => None,
            Some(Object::Stream(f)) if f.dict().get::<i64>(b"FunctionType") == Some(4) && [b"Domain".as_slice(), b"Range"].iter().all(|k| numbers_of(f.dict(), k).is_some_and(|v| v == [0.0, 1.0])) => Some(f.decoded().map_err(|_| odd)?.into_owned()),
            _ => return fail(odd),
        };
        // In a form that is itself moved, CoreGraphics writes that move twice.
        if self.moved {
            return fail("a soft mask in a form with a transform around it is not supported by this actool");
        }
        let matrix = multiply(&form.matrix, &state.ctm);
        let own = FormSource { matrix: IDENTITY, content: form.content, resources: form.resources, group: None, ..form };
        let outer = (std::mem::replace(&mut self.space, GENERIC), std::mem::replace(&mut self.inner, true));
        let items = self.inside(&own, State::initial(), false);
        let again = std::mem::replace(&mut self.again, true);
        let placed = self.inside(&own, State { ctm: matrix, ..State::initial() }, false);
        self.again = again;
        (self.space, self.inner) = outer;
        let (items, placed) = (items?, placed?);
        if blends(&items) {
            return fail("a blend mode in a soft mask in a PDF is not supported by this actool");
        }
        // (Its box is cut to the page's, whatever its matrix.)
        let [x, y, w, h] = own.bounds;
        let bounds = common([x, y, x + w, y + h], [0.0, 0.0, self.size.0, self.size.1]);
        if bounds[0] >= bounds[2] || bounds[1] >= bounds[3] {
            return fail(odd);
        }
        Ok(Mask { items, placed, luminosity, backdrop, bounds, matrix, transfer })
    }

    /// What a content stream paints, from `state` on.
    fn replay(&mut self, content: &[u8], resources: &hayro::hayro_syntax::page::Resources, mut state: State) -> Result<Vec<Item>, String> {
        let [default_gray, default_rgb] = self.defaults(resources)?;
        let states = &resources.ext_g_states;
        self.names_blend |= !self.inner && states.keys().filter_map(|k| states.get::<Dict>(k.as_ref())).any(|s| s.contains_key(b"BM") && Blend::of(&s) != Some(Blend::Normal));
        let mut items = Vec::new();
        let mut stack: Vec<State> = Vec::new();
        let mut path: Vec<Segment> = Vec::new();
        let mut current = (0.0, 0.0);
        let mut start = (0.0, 0.0);
        let mut pending_clip: Option<bool> = None;
        let mut operands: Vec<Token> = Vec::new();

        // The marked content open.
        let mut marks = 0;
        for t in tokens(content)? {
            let Token::Operator(op) = t else {
                operands.push(t);
                continue;
            };
            let nums: Vec<f64> = operands.iter().filter_map(|t| if let Token::Number(n) = t { Some(*n) } else { None }).collect();
            let want = |n: usize| -> Result<(), String> {
                if nums.len() != n || operands.len() != n {
                    return fail(format!("PDF operator {op} with these operands is not supported by this actool"));
                }
                Ok(())
            };
            match op.as_str() {
                "q" => {
                    want(0)?;
                    stack.push(state.clone());
                }
                "Q" => {
                    want(0)?;
                    state = stack.pop().ok_or("a PDF's content restores more than it saves")?;
                }
                "cm" => {
                    want(6)?;
                    let m: Matrix = nums[..6].try_into().expect("six");
                    state.ctm = multiply(&m, &state.ctm);
                    let [a, b, c, d, ..] = state.ctm;
                    state.turned |= turned(&state.ctm);
                    if !((a * d - b * c).abs() > 1e-5 * a.hypot(b) * c.hypot(d)) {
                        return fail("a transform in a PDF that flattens what it's for is not supported by this actool");
                    }
                }
                "w" => {
                    want(1)?;
                    state.width = nums[0];
                }
                "J" | "j" => {
                    want(1)?;
                    let v = nums[0];
                    if v.fract() != 0.0 || !(0.0..=2.0).contains(&v) {
                        return fail(format!("{op} {v} in a PDF is not supported by this actool"));
                    }
                    if op == "J" { state.cap = v as i64 } else { state.join = v as i64 }
                }
                // One under 1 is ignored.
                "M" => {
                    want(1)?;
                    if nums[0] >= 1.0 {
                        state.miter = nums[0];
                    }
                }
                // The flatness changes neither what is written nor what is drawn.
                "i" => want(1)?,
                "ri" => {
                    let [Token::Name(name)] = operands.as_slice() else {
                        return fail("ri with these operands is not supported by this actool");
                    };
                    state.intent = INTENTS.into_iter().find(|i| i == name).unwrap_or(INTENTS[0]);
                }
                "d" => {
                    let [Token::Array(a), Token::Number(phase)] = operands.as_slice() else {
                        return fail("a dash other than an array and a phase is not supported by this actool");
                    };
                    state.dash = (a.clone(), if a.is_empty() { 0.0 } else { *phase });
                }
                "g" | "G" => {
                    want(1)?;
                    let c = [unit(nums[0]), 0.0, 0.0];
                    set_colour(&mut state, op == "G", default_gray.map_or(Colour::Gray(c[0]), |s| Colour::Icc(s, 1, c)));
                }
                "rg" | "RG" => {
                    want(3)?;
                    let c = [nums[0], nums[1], nums[2]].map(unit);
                    set_colour(&mut state, op == "RG", default_rgb.map_or(Colour::Rgb(c), |s| Colour::Icc(s, 3, c)));
                }
                "k" | "K" => {
                    want(4)?;
                    set_colour(&mut state, op == "K", Colour::Cmyk([nums[0], nums[1], nums[2], nums[3]].map(unit)));
                }
                "cs" | "CS" => {
                    let [Token::Name(name)] = operands.as_slice() else {
                        return fail(format!("{op} with these operands is not supported by this actool"));
                    };
                    let colour = match name.as_str() {
                        "DeviceGray" => default_gray.map_or(Colour::Gray(0.0), |s| Colour::Icc(s, 1, [0.0; 3])),
                        "DeviceRGB" => default_rgb.map_or(Colour::Rgb([0.0; 3]), |s| Colour::Icc(s, 3, [0.0; 3])),
                        "DeviceCMYK" => Colour::Cmyk([0.0, 0.0, 0.0, 1.0]),
                        // (Nothing is painted until one is named; one there is
                        // stays.)
                        "Pattern" => match if op == "CS" { state.stroke.0 } else { state.fill.0 } {
                            Colour::Pattern(now) => Colour::Pattern(now),
                            _ => Colour::Pattern(usize::MAX),
                        },
                        other => {
                            let n = Name::new_unescaped(other.as_bytes());
                            match resources.get_color_space(&n).and_then(own_space) {
                                Some((profile, components)) => Colour::Icc(self.resources.profile(&profile, components)?, components, [0.0; 3]),
                                None => return fail(format!("colour space {other} in a PDF is not supported by this actool")),
                            }
                        }
                    };
                    set_colour(&mut state, op == "CS", colour);
                    if op == "CS" {
                        state.stroke.1 = 1.0;
                    } else {
                        state.fill.1 = 1.0;
                    }
                }
                "sc" | "SC" | "scn" | "SCN" => {
                    let stroke = op.starts_with('S');
                    let current = if stroke { state.stroke.0 } else { state.fill.0 };
                    if let (Colour::Pattern(_), [Token::Name(name)]) = (current, operands.as_slice()) {
                        let pattern = resources.get_pattern(&Name::new_unescaped(name.as_bytes())).ok_or_else(|| format!("pattern {name} isn't in the PDF's resources"))?;
                        let pattern = self.pattern(pattern)?;
                        set_colour(&mut state, stroke, Colour::Pattern(pattern));
                        operands.clear();
                        continue;
                    }
                    if operands.len() != nums.len() {
                        return fail(format!("{op} with a pattern is not supported by this actool"));
                    }
                    // (The last ones count, of more than the space takes: a
                    // soft mask starts in grey, whatever its colours are
                    // written for.)
                    let last = |n: usize| nums.len().checked_sub(n).map(|from| &nums[from..]);
                    let colour = match current {
                        Colour::Gray(_) => last(1).map(|n| Colour::Gray(unit(n[0]))),
                        Colour::Rgb(_) => last(3).map(|n| Colour::Rgb([n[0], n[1], n[2]].map(unit))),
                        Colour::Cmyk(_) => last(4).map(|n| Colour::Cmyk([n[0], n[1], n[2], n[3]].map(unit))),
                        Colour::Icc(space, 1, _) => last(1).map(|n| Colour::Icc(space, 1, [unit(n[0]), 0.0, 0.0])),
                        Colour::Icc(space, 3, _) => last(3).map(|n| Colour::Icc(space, 3, [n[0], n[1], n[2]].map(unit))),
                        _ => None,
                    };
                    let Some(colour) = colour else {
                        return fail(format!("{op} with these operands is not supported by this actool"));
                    };
                    set_colour(&mut state, stroke, colour);
                }
                "gs" => {
                    let [Token::Name(name)] = operands.as_slice() else {
                        return fail("gs with these operands is not supported by this actool");
                    };
                    let n = Name::new_unescaped(name.as_bytes());
                    let dict = resources.get_ext_g_state(&n).ok_or_else(|| format!("ExtGState {name} isn't in the PDF's resources"))?;
                    for key in dict.keys() {
                        match key.as_str() {
                            "Type" => {}
                            "ca" => {
                                state.alphas.0 = opacity(dict.get(b"ca"))?;
                                state.fill.1 = state.alphas.0;
                            }
                            "CA" => {
                                state.alphas.1 = opacity(dict.get(b"CA"))?;
                                state.stroke.1 = state.alphas.1;
                            }
                            "LW" => state.width = Some(short(dict.get(b"LW"))?).filter(|w| *w >= 0.0).ok_or("an ExtGState's LW isn't a width")?,
                            "LC" => state.cap = dict.get::<i64>(b"LC").filter(|c| (0..=2).contains(c)).ok_or("an ExtGState's LC isn't a cap")?,
                            "LJ" => state.join = dict.get::<i64>(b"LJ").filter(|j| (0..=2).contains(j)).ok_or("an ExtGState's LJ isn't a join")?,
                            "ML" => state.miter = Some(short(dict.get(b"ML"))?).filter(|m| *m >= 1.0).ok_or("an ExtGState's ML under 1 is not supported by this actool")?,
                            "OPM" => state.overprint_mode = dict.get::<i64>(b"OPM").filter(|m| (0..=1).contains(m)).ok_or("an ExtGState's OPM isn't 0 or 1")?,
                            // What CoreGraphics leaves out (27 probes).
                            "AIS" | "TK" => {}
                            "SA" => state.adjust = dict.get::<bool>(b"SA").ok_or("an ExtGState's SA isn't true or false")?,
                            "BM" => state.blend = Blend::of(&dict).ok_or("this blend mode in a PDF is not supported by this actool")?,
                            "SMask" if dict.get::<Name>(b"SMask").is_some_and(|n| n.as_ref() == b"None") => state.mask = None,
                            "SMask" => {
                                let mask = dict.get::<Dict>(b"SMask").ok_or("an ExtGState's SMask isn't a mask")?;
                                let mask = self.soft_mask(&mask, &state)?;
                                state.mask = Some((self.number(), Rc::new(mask)));
                            }
                            "OP" if dict.get::<bool>(b"OP") == Some(false) => {}
                            "op" if dict.get::<bool>(b"op") == Some(false) => {}
                            other => return fail(format!("ExtGState key {other} in a PDF is not supported by this actool")),
                        }
                    }
                }
                "sh" => {
                    let [Token::Name(name)] = operands.as_slice() else {
                        return fail("sh with these operands is not supported by this actool");
                    };
                    let shading = match resources.get_shading(&Name::new_unescaped(name.as_bytes())) {
                        Some(Object::Dict(d)) => self.shading(&d)?,
                        _ => return fail("a gradient of this kind in a PDF is not supported by this actool"),
                    };
                    if state.clip_rect == Some([0.0; 4]) {
                        return fail("a gradient through an empty clip in a PDF is not supported by this actool");
                    }
                    items.push(Item::Shade(state.clone(), shading));
                }
                "Do" => {
                    let [Token::Name(name)] = operands.as_slice() else {
                        return fail("Do with these operands is not supported by this actool");
                    };
                    let form = resources.get_x_object(&Name::new_unescaped(name.as_bytes())).ok_or_else(|| format!("XObject {name} isn't in the PDF's resources"))?;
                    match form.dict().get::<Name>(b"Subtype").as_ref().map(|n| n.as_ref()) {
                        Some(b"Form") if default_gray.is_none() && default_rgb.is_none() => {}
                        Some(b"Form") => return fail("a PDF with a default colour space and forms is not supported by this actool"),
                        Some(b"Image") => {
                            let image = self.image(&form, default_gray, default_rgb)?;
                            items.push(Item::Image(state.clone(), image));
                            operands.clear();
                            continue;
                        }
                        _ => return fail("an XObject of this kind in a PDF is not supported by this actool"),
                    }
                    let form = self.form(&form)?;
                    items.extend(self.paint_form(&form, &state)?);
                }
                // Marks aren't written again (seven probes); a hidden layer's
                // content isn't either. `BX` and `EX` say what to do with operators
                // that aren't known, and none here is unknown.
                "BMC" | "BDC" => {
                    if matches!(operands.first(), Some(Token::Name(n)) if n == "OC") && hides_layers(self.pdf) {
                        return fail("a PDF with hidden layers is not supported by this actool");
                    }
                    // These are written again, with what they say, and drawn by it.
                    if matches!(operands.first(), Some(Token::Name(n)) if n.starts_with("AAPL:")) {
                        return fail("a PDF with layer styles (AAPL:Style) is not supported by this actool");
                    }
                    marks += 1;
                }
                "MP" | "DP" => {}
                "BX" | "EX" => want(0)?,
                "EMC" => {
                    want(0)?;
                    marks -= 1;
                    if marks < 0 {
                        return fail("a PDF's content ends more marks than it begins");
                    }
                }
                "m" => {
                    want(2)?;
                    current = (nums[0], nums[1]);
                    start = current;
                    // One after another takes its place.
                    if matches!(path.last(), Some(Segment::Move(..))) {
                        path.pop();
                    }
                    path.push(Segment::Move(nums[0], nums[1]));
                }
                "l" => {
                    want(2)?;
                    if path.is_empty() {
                        return fail("a PDF path that doesn't begin with m or re is not supported by this actool");
                    }
                    current = (nums[0], nums[1]);
                    path.push(Segment::Line(nums[0], nums[1]));
                }
                "c" | "v" | "y" => {
                    want(if op == "c" { 6 } else { 4 })?;
                    if path.is_empty() {
                        return fail("a PDF path that doesn't begin with m or re is not supported by this actool");
                    }
                    let c = match op.as_str() {
                        "c" => [nums[0], nums[1], nums[2], nums[3], nums[4], nums[5]],
                        // (The current point is the kept path's, taken back.)
                        "v" => {
                            let from = if state.ctm == IDENTITY { current } else { solved(&state.ctm, apply(&state.ctm, current)) };
                            [from.0, from.1, nums[0], nums[1], nums[2], nums[3]]
                        }
                        _ => [nums[0], nums[1], nums[2], nums[3], nums[2], nums[3]],
                    };
                    current = (c[4], c[5]);
                    path.push(Segment::Curve(c));
                }
                "h" => {
                    want(0)?;
                    if !matches!(path.last(), None | Some(Segment::Close | Segment::Rect(..))) {
                        path.push(Segment::Close);
                    }
                    current = start;
                }
                "re" => {
                    want(4)?;
                    path.push(Segment::Rect(nums[0], nums[1], nums[2], nums[3]));
                    current = (nums[0], nums[1]);
                    start = current;
                }
                "W" | "W*" => {
                    want(0)?;
                    pending_clip = Some(op == "W*");
                }
                "f" | "F" | "f*" | "S" | "s" | "B" | "B*" | "b" | "b*" | "n" => {
                    want(0)?;
                    let closes = matches!(op.as_str(), "s" | "b" | "b*");
                    if closes && !matches!(path.last(), None | Some(Segment::Close | Segment::Rect(..))) {
                        path.push(Segment::Close);
                    }
                    let paint = match op.as_str() {
                        "f" | "F" => "f",
                        "f*" => "f*",
                        "S" | "s" => "S",
                        "B" | "b" => "B",
                        "B*" | "b*" => "B*",
                        _ => "n",
                    };
                    if paint != "n" {
                        if matches!(paint, "S" | "B" | "B*") && !path.is_empty() {
                            state.adjusted = state.adjust;
                        }
                        let unnamed = |c: (Colour, f64)| c.0 == Colour::Pattern(usize::MAX);
                        if paint != "S" && unnamed(state.fill) || !paint.starts_with('f') && unnamed(state.stroke) {
                            return fail("a PDF that paints with no pattern named is not supported by this actool");
                        }
                        if !path.is_empty() {
                            items.push(Item::Paint(self.placed(&state)?, path.clone(), paint));
                        }
                    }
                    if let Some(even_odd) = pending_clip.take() {
                        let number = self.number();
                        add_clip(&mut state, &path, even_odd, number)?;
                    }
                    path.clear();
                }
                other => return fail(format!("PDF operator {other} is not supported by this actool")),
            }
            operands.clear();
        }
        if !path.is_empty() || !operands.is_empty() {
            return fail("a PDF's content ends inside a path");
        }
        Ok(items)
    }
}

/// The sides of what two boxes share.
fn common(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])]
}

/// A box's sides as they are when it's kept as a corner and a size: the far
/// ones a last bit off, which shows where one is taken out to a whole point.
fn sized([x0, y0, x1, y1]: [f64; 4]) -> [f64; 4] {
    [x0, y0, x0 + (x1 - x0), y0 + (y1 - y0)]
}

/// What a group's rectangular clips leave: those after the first, which stands
/// for what's around the group, taken together, and then that one. The order
/// shows in the last bits.
fn left_by(made: &[Clip]) -> Option<[f64; 4]> {
    let mut rects = made.iter().filter_map(|c| if let [Segment::Rect(x, y, w, h)] = c.path[..] { Some([x, y, x + w, y + h]) } else { None });
    let first = rects.next()?;
    Some(match rects.reduce(|a, b| sized(common(a, b))) {
        Some(rest) => sized(common(first, rest)),
        None => first,
    })
}

/// The sides of the box of a path's points, its curves' control points
/// among them; None without a point.
fn hull(path: &[Segment]) -> Option<[f64; 4]> {
    let points = path.iter().flat_map(|s| match *s {
        Segment::Move(x, y) | Segment::Line(x, y) => vec![(x, y)],
        Segment::Rect(x, y, w, h) => vec![(x, y), (x + w, y + h)],
        Segment::Curve(c) => vec![(c[0], c[1]), (c[2], c[3]), (c[4], c[5])],
        Segment::Close => Vec::new(),
    });
    points.fold(None, |b: Option<[f64; 4]>, (x, y)| Some(b.map_or([x, y, x, y], |b| [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)])))
}

/// The sides of a path's box, its curves' own; None without a point.
fn sides_of(path: &[Segment]) -> Option<[f64; 4]> {
    let mut points: Vec<(f64, f64)> = Vec::new();
    for s in path {
        match *s {
            Segment::Move(x, y) | Segment::Line(x, y) => points.push((x, y)),
            Segment::Rect(x, y, w, h) => points.extend([(x, y), (x + w, y + h)]),
            Segment::Curve(c) => {
                let from = points.last().copied().unwrap_or((c[0], c[1]));
                let at = |a: [f64; 4], t: f64| {
                    let u = 1.0 - t;
                    u * u * u * a[0] + 3.0 * u * u * t * a[1] + 3.0 * u * t * t * a[2] + t * t * t * a[3]
                };
                let (xs, ys) = ([from.0, c[0], c[2], c[4]], [from.1, c[1], c[3], c[5]]);
                for a in [xs, ys] {
                    let (p, q, r) = (a[3] - a[0] + 3.0 * (a[1] - a[2]), 2.0 * (a[0] - 2.0 * a[1] + a[2]), a[1] - a[0]);
                    let roots = if p.abs() < 1e-12 {
                        [-r / q, f64::NAN]
                    } else {
                        let d = (q * q - 4.0 * p * r).sqrt();
                        [(-q + d) / (2.0 * p), (-q - d) / (2.0 * p)]
                    };
                    points.extend(roots.into_iter().filter(|t| (0.0..=1.0).contains(t)).map(|t| (at(xs, t), at(ys, t))));
                }
                points.push((c[4], c[5]));
            }
            Segment::Close => {}
        }
    }
    let first = *points.first()?;
    Some(points.iter().fold([first.0, first.1, first.0, first.1], |b, p| [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)]))
}

/// Where an image is.
const UNIT_SQUARE: [Segment; 1] = [Segment::Rect(0.0, 0.0, 1.0, 1.0)];

/// The box of what items paint, as a group has it; None for nothing. A
/// stroke's is its path's, with its width, or half of it times the miter limit
/// for a mitered join, all round.
fn bounds(items: &[Item]) -> Option<[f64; 4]> {
    // (Kept as a corner and a size at each step.)
    put_together(items, &sized)
}

/// `bounds`, each step's box kept as `sized` has it.
fn put_together(items: &[Item], sized: &dyn Fn([f64; 4]) -> [f64; 4]) -> Option<[f64; 4]> {
    let mut all: Option<[f64; 4]> = None;
    for item in items {
        let (state, own) = match item {
            Item::Group(state, group) => (state, put_together(&group.items, sized)),
            Item::Beside(state, bounds) => (state, *bounds),
            Item::Shade(state, _) => (state, Some([-1e9, -1e9, 1e9, 1e9])),
            Item::Image(state, _) => (state, hull(&transformed(&UNIT_SQUARE, &state.ctm))),
            Item::Paint(state, path, op) => {
                let mut b = sides_of(&transformed(path, &state.ctm));
                if op.starts_with(['S', 'B']) {
                    let around = state.width * if state.join == 0 { (state.miter / 2.0).max(1.0) } else { 1.0 };
                    let [a, b1, c, d, ..] = state.ctm;
                    let (x, y) = ((a * around + c * around).abs(), (b1 * around + d * around).abs());
                    b = b.map(|b| if around > 0.0 { [b[0] - x, b[1] - y, b[2] + x, b[3] + y] } else { [f64::MIN, f64::MIN, f64::MAX, f64::MAX] });
                }
                (state, b)
            }
        };
        let Some(own) = own else { continue };
        let own = sized(state.within.map_or(sized(own), |w| common(sized(own), sized(w))));
        if own[2] > own[0] && own[3] > own[1] {
            all = Some(all.map_or(own, |b| sized([b[0].min(own[0]), b[1].min(own[1]), b[2].max(own[2]), b[3].max(own[3])])));
        }
    }
    all
}

/// Whether two boxes, not meeting in this, touch the same pixels.
fn shared([x0, y0, x1, y1]: [f64; 4]) -> bool {
    x1.ceil() > x0.floor() && y1.ceil() > y0.floor()
}

/// Whether any of what's painted is blended.
fn blends(items: &[Item]) -> bool {
    items.iter().any(|i| i.state().blend != Blend::Normal || matches!(i, Item::Group(_, g) if blends(&g.items)))
}

/// Joins what a line isn't broken inside, a reference or a box.
const JOINED: char = '\u{1}';

fn reference(object: usize) -> String {
    format!("{object}{JOINED}0{JOINED}R")
}

/// `[…]` as one token.
fn joined(numbers: &[f64]) -> Result<String, String> {
    let numbers: Vec<String> = numbers.iter().map(|n| number(*n)).collect::<Result<_, _>>()?;
    Ok(format!("[{}]", numbers.join(&JOINED.to_string())))
}

impl Page {
    /// The file CoreGraphics writes for it, with `profile`'s ICC profiles.
    fn write(&self, info: &[String], id: &[String; 2], profile: &dyn Fn(usize) -> Result<Vec<u8>, String>) -> Result<Vec<u8>, String> {
        let mut d = Document { file: b"%PDF-1.3\n%\xc4\xe5\xf2\xe5\xeb\xa7\xf3\xa0\xd0\xc4\xc6\n".to_vec(), offsets: Vec::new(), next: 5, spaces: Vec::new(), states: Vec::new(), patterns: Vec::new(), shadings: Vec::new(), images: Vec::new(), images_written: 0, forms: 0, grouped: false, transfers: Vec::new(), queue: Default::default(), resources: &self.resources, profile };
        let (content, used) = d.content(&self.items, false)?;
        d.stream(4, "", content.as_bytes());
        d.object(1, b"<< /Type /Page /Parent 2 0 R /Resources 3 0 R /Contents 4 0 R >>");
        d.write_resources(3, used)?;
        d.finish()?;
        let (width, height) = self.size;
        d.text(2, &format!("<< /Type /Pages /MediaBox {} /Count 1 /Kids [ {} ] >>", joined(&[0.0, 0.0, width, height])?.replace(JOINED, " "), reference(1)));
        let catalog = d.take();
        // (A mask alone isn't enough: 78 files of the app survey's.)
        let version = if d.grouped { " /Version /1.4" } else { "" };
        d.text(catalog, &format!("<< /Type /Catalog /Pages {}{version} >>", reference(2)));
        for (n, dict, function) in std::mem::take(&mut d.transfers).into_iter().rev() {
            d.stream(n, &dict, &function);
        }
        let mut entries = vec!["<<".to_string()];
        entries.extend_from_slice(info);
        entries.push(">>".into());
        let n = d.take();
        d.object(n, lines(&entries).as_bytes());
        let Document { mut file, mut offsets, next: size, .. } = d;
        offsets.sort();
        let xref = file.len();
        file.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
        // (A number kept for an object that was then not written has a line too.)
        let mut offsets = offsets.into_iter().peekable();
        for n in 1..size {
            let at = offsets.next_if(|(written, _)| *written == n).map_or(0, |(_, at)| at);
            file.extend_from_slice(format!("{at:010} 00000 n \n").as_bytes());
        }
        let trailer = format!("<< /Size {size} /Root {} /Info {} /ID [ <{}> <{}> ] >>", reference(catalog), reference(catalog + 1), id[0], id[1]);
        file.extend_from_slice(format!("trailer\n{}\nstartxref\n{xref}\n%%EOF\n", wrap(&trailer)).as_bytes());
        Ok(file)
    }
}

impl Document<'_> {
    fn take(&mut self) -> usize {
        self.next += 1;
        self.next - 1
    }

    fn object(&mut self, n: usize, body: &[u8]) {
        self.offsets.push((n, self.file.len()));
        self.file.extend_from_slice(format!("{n} 0 obj\n").as_bytes());
        self.file.extend_from_slice(body);
        self.file.extend_from_slice(b"\nendobj\n");
    }

    fn text(&mut self, n: usize, body: &str) {
        self.object(n, wrap(body).as_bytes());
    }

    fn stream(&mut self, n: usize, dict: &str, data: &[u8]) {
        self.filtered(n, dict, "FlateDecode", &crate::image::zlib_level_1(data));
    }

    /// One of bytes already through its filter.
    fn filtered(&mut self, n: usize, dict: &str, filter: &str, data: &[u8]) {
        let mut s = wrap(&format!("<< {dict}/Length {} /Filter /{filter} >>", data.len())).into_bytes();
        s.extend_from_slice(b"\nstream\n");
        s.extend_from_slice(data);
        s.extend_from_slice(b"\nendstream");
        self.object(n, &s);
    }

    /// The place of a space, with a name and an object from now on.
    fn space(&mut self, space: usize) -> usize {
        self.spaces.iter().position(|s| s.0 == space).unwrap_or_else(|| {
            let object = (![DEVICE_GRAY, DEVICE_CMYK, DEVICE_RGB].contains(&space)).then(|| self.take());
            self.spaces.push((space, object, object.is_none()));
            self.spaces.len() - 1
        })
    }

    /// The place of a pattern: it takes an object's number that isn't written
    /// before its own.
    fn pattern(&mut self, pattern: usize) -> usize {
        self.patterns.iter().position(|p| p.0 == pattern).unwrap_or_else(|| {
            self.take();
            let object = self.take();
            self.patterns.push((pattern, object, false));
            self.patterns.len() - 1
        })
    }

    fn shading(&mut self, shading: usize) -> usize {
        self.shadings.iter().position(|s| s.0 == shading).unwrap_or_else(|| {
            let object = self.take();
            self.shadings.push((shading, object, false));
            self.shadings.len() - 1
        })
    }

    /// The patterns still to be written, then the shadings; gives the functions
    /// that are tables of values, which follow the spaces.
    fn write_gradients(&mut self) -> Result<Vec<(usize, String, Vec<u8>)>, String> {
        let mut tables = Vec::new();
        for i in 0..self.patterns.len() {
            let (pattern, object, false) = self.patterns[i] else { continue };
            self.patterns[i].2 = true;
            let resources = self.resources;
            let p = &resources.patterns[pattern];
            let shading = self.shading(p.shading);
            let matrix = if p.matrix == IDENTITY { String::new() } else { format!("/Matrix{JOINED}{} ", joined(&p.matrix)?) };
            // (A line with a matrix goes on for a character more here too.)
            let text = format!("<< /Type /Pattern /PatternType 2 {matrix}/Shading {} >>", reference(self.shadings[shading].1));
            let most = if matrix.is_empty() { 73 } else { 74 };
            self.object(object, lines_from(&text.split(' ').collect::<Vec<_>>(), most).as_bytes());
        }
        for i in 0..self.shadings.len() {
            let (shading, object, false) = self.shadings[i] else { continue };
            self.shadings[i].2 = true;
            let resources = self.resources;
            let s = &resources.shadings[shading].1;
            let space = self.group_space(s.space);
            let function = self.take();
            let coords = s.coords.iter().map(|v| number(*v)).collect::<Result<Vec<_>, _>>()?.join(" ");
            let kind = if s.coords.len() == 4 { 2 } else { 3 };
            self.text(object, &format!("<< /ColorSpace {space} /ShadingType {kind} /Coords [ {coords} ] /Domain [ 0 1 ] /Extend [ {} {} ] /Function {} >>", s.extend[0], s.extend[1], reference(function)));
            let (dict, data) = s.function.write()?;
            if s.function.tabled() {
                tables.push((function, dict, data));
            } else {
                self.transfers.push((function, dict, data));
            }
        }
        Ok(tables)
    }

    /// The place of an image, which its name has the number of.
    fn image(&mut self, image: usize) -> usize {
        self.images.iter().position(|i| (i.0, i.1) == (image, false)).unwrap_or_else(|| {
            let object = self.take();
            self.images.push((image, false, object));
            self.images.len() - 1
        })
    }

    /// The number in the name of the image at a place: masks have none.
    fn image_name(&self, place: usize) -> usize {
        self.images[..=place].iter().filter(|i| !i.1).count()
    }

    /// The images still to be written, then their masks: each one's own, though
    /// two share it in the page.
    fn write_images(&mut self) {
        while let Some(&(image, mask, object)) = self.images.get(self.images_written) {
            self.images_written += 1;
            let resources = self.resources;
            let i = &resources.images[image].1;
            let size = format!("/Type /XObject /Subtype /Image /Width {} /Height {}", i.width, i.height);
            let interpolate = |yes: bool| if yes { " /Interpolate true" } else { "" };
            if mask {
                let m = i.mask.as_ref().expect("a mask to write");
                self.stream(object, &format!("{size} /ColorSpace /DeviceGray{} /BitsPerComponent 8 ", interpolate(m.interpolate)), &m.data);
                continue;
            }
            let space = self.group_space(i.space);
            let mut dict = format!("{size}{} /ColorSpace {space} ", interpolate(i.interpolate));
            if i.mask.is_some() {
                let object = self.take();
                self.images.push((image, true, object));
                self.grouped = true;
                dict.push_str(&format!("/SMask {} ", reference(object)));
            }
            dict.push_str("/BitsPerComponent 8 ");
            match &i.file {
                Some(file) => self.filtered(object, &dict, "DCTDecode", file),
                None => self.stream(object, &dict, &i.data),
            }
        }
    }

    /// A space as a group names it.
    fn group_space(&mut self, space: usize) -> String {
        let i = self.space(space);
        self.spaces[i].1.map_or_else(|| "/DeviceCMYK".into(), reference)
    }

    /// Another form: its name's number, its resources' object and its own.
    fn form(&mut self) -> (usize, usize, usize) {
        self.forms += 1;
        (self.forms, self.take(), self.take())
    }

    /// The content stream of items.
    fn content(&mut self, items: &[Item], grouped: bool) -> Result<(String, Used), String> {
        let mut w = Writer { grouped, written_paths: Vec::new(), document: self, used: Used::default(), out: vec!["q".into(), "Q".into()], written: State::initial(), open: false, painted: false, drawn: false, recolour: false, error: None };
        for item in items {
            match item {
                Item::Paint(state, path, op) => w.paint(state, path, op),
                Item::Group(state, group) => w.group(state, group),
                Item::Shade(state, shading) => w.shade(state, *shading),
                Item::Image(state, image) => w.image(state, *image),
                Item::Beside(..) => {}
            }
        }
        if w.open {
            w.push("Q");
        }
        match w.error {
            Some(e) => Err(e),
            None => Ok((lines(&w.out), w.used)),
        }
    }

    /// A stream's resources.
    fn write_resources(&mut self, n: usize, used: Used) -> Result<(), String> {
        let mut dict = if used.images.is_empty() { "<< /ProcSet [ /PDF ] " } else { "<< /ProcSet [ /PDF /ImageB /ImageC /ImageI ] " }.to_string();
        if !used.spaces.is_empty() {
            dict.push_str("/ColorSpace << ");
            for i in used.spaces {
                dict.push_str(&format!("/Cs{} {} ", i + 1, reference(self.spaces[i].1.expect("a colour's space has an object"))));
            }
            dict.push_str(">> ");
        }
        if !used.states.is_empty() {
            dict.push_str("/ExtGState << ");
            for i in used.states {
                let object = self.states[i].1.unwrap_or_else(|| self.take());
                self.states[i].1 = Some(object);
                dict.push_str(&format!("/Gs{} {} ", i + 1, reference(object)));
            }
            dict.push_str(">> ");
        }
        if !used.forms.is_empty() || !used.images.is_empty() {
            dict.push_str("/XObject << ");
            for &i in &used.images {
                dict.push_str(&format!("/Im{} {} ", self.image_name(i), reference(self.images[i].2)));
            }
            for f in &used.forms {
                dict.push_str(&format!("/Fm{} {} ", f.number, reference(f.object)));
            }
            dict.push_str(">> ");
        }
        for (key, name, used, all) in [("Pattern", "P", &used.patterns, &self.patterns), ("Shading", "Sh", &used.shadings, &self.shadings)] {
            if !used.is_empty() {
                let each: String = used.iter().map(|&i| format!("/{name}{} {} ", i + 1, reference(all[i].1))).collect();
                dict.push_str(&format!("/{key} << {each}>> "));
            }
        }
        dict.push_str(">>");
        self.text(n, &dict);
        self.queue.extend(used.forms);
        Ok(())
    }

    /// The forms still to be written, one after another, those in them last.
    fn write_forms(&mut self) -> Result<(), String> {
        while let Some(f) = self.queue.pop_front() {
            // How the box is put together shows in its last bits: a digit that
            // depends on one isn't known.
            let bit = f.group.bounds.iter().fold(0.0, |m: f64, v| m.max(v.abs())) * 4e-16;
            let sides = [f.group.bounds, put_together(&f.group.items, &|b| b).unwrap_or(f.group.bounds)];
            for (v, plain) in sides[0].iter().zip(sides[1]) {
                let text = number(*v)?;
                if text != number(plain)? || number(v - bit)? != number(v + bit)? || v.abs() < 1.0 && text.contains('.') && text.ends_with('0') {
                    return fail("a group in a PDF whose box is on a tie between two digits is not supported by this actool");
                }
            }
            let space = self.group_space(f.group.space);
            let (content, inner) = self.content(&f.group.items, true)?;
            let dict = format!("/Type /XObject /Subtype /Form /FormType 1 /BBox {} /Resources {} /Group << /S /Transparency /CS {space} /I true /K false >> ", joined(&f.group.bounds)?, reference(f.resources));
            self.stream(f.object, &dict, content.as_bytes());
            self.write_resources(f.resources, inner)?;
        }
        Ok(())
    }

    /// The states and spaces the page's streams use, then the masks with
    /// theirs, until nothing is left.
    fn finish(&mut self) -> Result<(), String> {
        loop {
            self.write_forms()?;
            let tables = self.write_gradients()?;
            self.write_images();
            let mut masks = Vec::new();
            for i in 0..self.states.len() {
                let (setting, Some(object), false) = self.states[i].clone() else { continue };
                self.states[i].2 = true;
                let body = match setting {
                    Setting::Number("SA", value) => format!("/SA {}", value == 1.0),
                    Setting::Number(key, value) => format!("/{key} {}", number(value)?),
                    Setting::NoMask => "/SMask /None".into(),
                    Setting::Blend(mode) => format!("/BM /{mode:?}"),
                    Setting::Mask(_, mask) => {
                        let (_, resources, form) = self.form();
                        let transfer = mask.transfer.is_some().then(|| self.take());
                        let mut body = format!("/SMask << /G {} /S /{}", reference(form), if mask.luminosity.is_some() { "Luminosity" } else { "Alpha" });
                        if mask.luminosity.is_some() {
                            let backdrop: Vec<String> = mask.backdrop.iter().map(|v| number(*v)).collect::<Result<_, _>>()?;
                            body.push_str(&format!(" /BC [ {} ]", backdrop.join(" ")));
                        }
                        if let Some(transfer) = transfer {
                            body.push_str(&format!(" /TR {}", reference(transfer)));
                        }
                        body.push_str(" >>");
                        masks.push((mask, resources, form, transfer));
                        body
                    }
                };
                self.text(object, &format!("<< /Type /ExtGState {body} >>"));
            }
            let spaces: Vec<usize> = (0..self.spaces.len()).filter(|i| !self.spaces[*i].2).collect();
            let done = spaces.is_empty() && masks.is_empty();
            for i in spaces {
                let (space, object, _) = self.spaces[i];
                self.spaces[i].2 = true;
                let own = space.checked_sub(2).filter(|_| space != GENERIC).map(|i| &self.resources.profiles[i]);
                let icc = own.map_or_else(|| (self.profile)(space), |p| Ok(p.data.clone()))?;
                let gray = own.map_or(space == GRAY, |p| p.components == 1);
                let dict = if gray { "/N 1 /Alternate /DeviceGray " } else { "/N 3 /Alternate /DeviceRGB " };
                let stream = self.take();
                self.stream(stream, dict, &icc);
                self.text(object.expect("only a Device space has none"), &format!("[ /ICCBased {} ]", reference(stream)));
                // (The alternate takes a name too.)
                self.space(if gray { DEVICE_GRAY } else { DEVICE_RGB });
            }
            for (n, dict, data) in tables {
                self.stream(n, &dict, &data);
            }
            if done {
                return Ok(());
            }
            for (mask, resources, form, transfer) in masks {
                let space = mask.luminosity.map_or("/DeviceGray".into(), |own| self.group_space(own));
                let (content, used) = self.content(&mask.items, false)?;
                let matrix = if mask.matrix == IDENTITY { String::new() } else { format!("/Matrix{JOINED}{} ", joined(&mask.matrix)?) };
                let dict = format!("/Type /XObject /Subtype /Form /FormType 1 /Resources {} /BBox {} {matrix}/Group << /S /Transparency /CS {space} /I true /K false >> ", reference(resources), joined(&mask.bounds)?);
                self.stream(form, &dict, content.as_bytes());
                self.write_resources(resources, used)?;
                self.transfers.extend(transfer.zip(mask.transfer.clone()).map(|(n, f)| (n, "/FunctionType 4 /Domain [ 0 1 ] /Range [ 0 1 ] ".to_string(), f)));
            }
        }
    }
}

/// `text`'s tokens, a newline after one that ends a line of 73 characters.
fn wrap(text: &str) -> String {
    lines(&text.split(' ').collect::<Vec<_>>())
}

/// `tokens` as `wrap` joins them. After a group's kind that ends in column 73
/// there is a space before the newline, and a line that begins with a mask's
/// matrix goes on for a character more (16,000 forms and masks of ours, their
/// lines as long as can be).
fn lines<T: AsRef<str>>(tokens: &[T]) -> String {
    lines_from(tokens, 73)
}

/// `lines`, the first of up to `most` characters.
fn lines_from<T: AsRef<str>>(tokens: &[T], mut most: usize) -> String {
    let mut out = String::new();
    let mut column = 0;
    for (i, t) in tokens.iter().map(AsRef::as_ref).enumerate() {
        let t = t.replace(JOINED, " ");
        if i > 0 {
            let kind = column == 73 && tokens[i - 1].as_ref() == "/Transparency";
            if column >= most || kind {
                if kind {
                    out.push(' ');
                }
                out.push('\n');
                (column, most) = (0, if t.starts_with("/Matrix") { 74 } else { 73 });
            } else {
                out.push(' ');
                column += 1;
            }
        }
        out.push_str(&t);
        column += t.len();
    }
    out
}

/// A colour's component as CoreGraphics takes it.
fn unit(v: f64) -> f64 {
    v.clamp(0.0, 1.0)
}

/// An image's size, its bytes, and whether they're to be interpolated: of 8
/// bits a component, with none but the usual keys and those said. And the JPEG
/// they're from.
fn samples(image: &Stream, more: &[&str]) -> Result<(usize, usize, Vec<u8>, bool, Option<crate::photo::Photo>), String> {
    let dict = image.dict();
    let kind = "an image of this kind in a PDF is not supported by this actool";
    for key in dict.keys() {
        let key = key.as_str();
        if !["Type", "Subtype", "Width", "Height", "BitsPerComponent", "Interpolate", "Length", "Filter", "DecodeParms", "Name"].contains(&key) && !more.contains(&key) {
            return fail(format!("the key {key} of an image in a PDF is not supported by this actool"));
        }
    }
    let one = |key: &[u8]| dict.get::<i64>(key).filter(|v| (1..=20_000).contains(v)).map(|v| v as usize);
    let (Some(width), Some(height), Some(8)) = (one(b"Width"), one(b"Height"), one(b"BitsPerComponent")) else {
        return fail(kind);
    };
    let filters: Vec<Vec<u8>> = match dict.get::<hayro::hayro_syntax::object::Array>(b"Filter") {
        Some(a) => a.iter::<Name>().map(|n| n.as_ref().to_vec()).collect(),
        None => dict.get::<Name>(b"Filter").iter().map(|n| n.as_ref().to_vec()).collect(),
    };
    let photo = filters == [b"DCTDecode"];
    if !photo && filters.iter().any(|f| f == b"DCTDecode") {
        return fail("a PDF with a JPEG image compressed again is not supported by this actool");
    }
    if !photo && filters != [b"FlateDecode"] || photo && dict.contains_key(b"DecodeParms") {
        return fail(kind);
    }
    let interpolate = match dict.contains_key(b"Interpolate") {
        true => dict.get::<bool>(b"Interpolate").ok_or(kind)?,
        false => false,
    };
    if photo {
        let picture = crate::photo::Photo::read(&image.raw_data())?;
        if (picture.width, picture.height) != (width, height) {
            return fail("a JPEG of another size than its image's in a PDF is not supported by this actool");
        }
        return Ok((width, height, picture.pixels(1)?, interpolate, Some(picture)));
    }
    Ok((width, height, image.decoded().map_err(|_| kind)?.into_owned(), interpolate, None))
}

/// The profile of `[ /ICCBased … ]` and its components: one or three from 0
/// to 1.
fn own_space(space: hayro::hayro_syntax::object::Object) -> Option<(Vec<u8>, usize)> {
    use hayro::hayro_syntax::object::{Array, Name, Object, Stream};
    let Object::Array(a) = space else { return None };
    let mut parts = a.flex_iter();
    if parts.next::<Name>()?.as_ref() != b"ICCBased" {
        return None;
    }
    let stream = parts.next::<Stream>()?;
    let components = stream.dict().get::<i64>(b"N").filter(|n| [1, 3].contains(n))? as usize;
    if stream.dict().contains_key(b"Range") {
        let range: Vec<f64> = stream.dict().get::<Array>(b"Range")?.iter::<f64>().collect();
        if range != [0.0, 1.0].repeat(components) {
            return None;
        }
    }
    Some((stream.decoded().ok()?.into_owned(), components))
}

/// A number of a dictionary's, of up to six significant digits: more may be
/// read otherwise than the content's.
fn short(n: Option<f64>) -> Result<f64, String> {
    let n = n.ok_or("an ExtGState's value isn't a number")?;
    if (format!("{n:.5e}").parse::<f64>().expect("a number") - n).abs() > n.abs() * 1e-12 {
        return fail(format!("the number {n} in an ExtGState of a PDF is not supported by this actool"));
    }
    Ok(n)
}

/// An alpha as CoreGraphics writes it: to four decimals, halves up.
fn four_decimals(v: f64) -> f64 {
    ((v.abs() * 1e4 + 0.5 + 1e-7).floor() / 1e4).copysign(v)
}

/// An ExtGState's alpha, if how it's written is known. Of 3,000 alphas,
/// half of them halves of the fourth decimal, CoreGraphics rounded each as
/// `floor(x · 10⁴ + 0.5)` does, `x` its digits times a power of ten: that
/// takes the halves up but for some with zeros after the fifth decimal,
/// which the parsed number doesn't show.
fn opacity(n: Option<f64>) -> Result<f64, String> {
    let n = n.ok_or("an ExtGState's alpha isn't a number")?;
    let units = n * 1e4;
    if (units - units.round()).abs() < 1e-7 {
        return Ok(n);
    }
    let half = (units - units.floor() - 0.5).abs();
    let up = |k: i32| ((units.floor() * 10.0 + 5.0) * 10f64.powi(k - 5) * 10f64.powi(-k) * 1e4 + 0.5).floor() > units.floor();
    if !(0.0..=1.0).contains(&n) || (half < 1e-4 && (half > 1e-7 || !(5..=9).all(up))) {
        return fail(format!("the alpha {n} in an ExtGState of a PDF is not supported by this actool"));
    }
    Ok(n)
}

fn set_colour(state: &mut State, stroke: bool, colour: Colour) {
    if stroke {
        state.stroke = (colour, state.alphas.1);
    } else {
        state.fill = (colour, state.alphas.0);
    }
}

/// `path`, under the CTM, added to the clip: a rectangle is intersected
/// with the clip's rectangle, which is written after its paths (two
/// probes).
fn add_clip(state: &mut State, path: &[Segment], even_odd: bool, number: usize) -> Result<(), String> {
    if matches!(*path, [Segment::Rect(_, _, w, h)] if w == 0.0 || h == 0.0) && !upright(&state.ctm) {
        return fail("an empty clip in a PDF is not supported by this actool");
    }
    add_clipped(state, clipped(path, &state.ctm), even_odd, number)
}

/// A form's box added to the clip: a rectangle under a transform that keeps
/// it upright, though mirrored.
fn clip_to_box(state: &mut State, [x, y, w, h]: [f64; 4], number: usize) -> Result<(), String> {
    let path = [Segment::Rect(x, y, w, h)];
    let path = if axes(&state.ctm) { vec![between(apply(&state.ctm, (x, y)), apply(&state.ctm, (x + w, y + h)))] } else { transformed(&path, &state.ctm) };
    add_clipped(state, path, false, number)
}

fn add_clipped(state: &mut State, path: Vec<Segment>, even_odd: bool, number: usize) -> Result<(), String> {
    // (A clip without a point leaves nothing.)
    let own = hull(&path).unwrap_or([0.0; 4]);
    state.within = Some(state.within.map_or(own, |w| common(own, w)));
    if let [Segment::Rect(x, y, w, h)] = path.as_slice() {
        let (x0, y0, x1, y1) = match state.clip_rect {
            Some([a, b, c, d]) => (a.max(*x), b.max(*y), (a + c).min(x + w), (b + d).min(y + h)),
            None => (*x, *y, x + w, y + h),
        };
        // Rectangles apart leave an empty one at the origin (4 probes).
        if x1 < x0 || y1 < y0 {
            state.clip_rect = Some([0.0; 4]);
            state.clip_number = number;
            state.made.push(Clip { path, even_odd: false });
            return Ok(());
        }
        if x1 == x0 || y1 == y0 || state.clip_rect == Some([0.0; 4]) {
            return fail("an empty clip in a PDF is not supported by this actool");
        }
        state.clip_doubt |= state.clip_rect.is_some_and(|r| {
            let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
            r != [*x, *y, *w, *h] && near(r[0], x0) && near(r[1], y0) && near(r[0] + r[2], x1) && near(r[1] + r[3], y1) && (near(x + w, x1) || near(y + h, y1) || near(*x, x0) || near(*y, y0))
        });
        // One around the last changes nothing, though it does where it's only
        // around what the last and those before leave.
        let last = state.made.iter().rev().find_map(|c| if let [Segment::Rect(a, b, c, d)] = c.path[..] { Some([a, b, a + c, b + d]) } else { None });
        if last.is_none_or(|[a, b, c, d]| *x > a || *y > b || x + w < c || y + h < d) {
            state.clip_rect = Some([x0, y0, x1 - x0, y1 - y0]);
            state.clip_number = number;
            state.made.push(Clip { path, even_odd: false });
        }
        return Ok(());
    }
    state.made.push(Clip { path: path.clone(), even_odd });
    state.clip.push(Clip { path, even_odd });
    state.clip_number = number;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-page PDF of `content`, as the probes were written.
    fn pdf(content: &str, resources: &str) -> Vec<u8> {
        pdf_with(content, resources, "", "")
    }

    /// The content written for a page.
    fn content_of(data: &[u8]) -> Result<String, String> {
        let page = read(data)?;
        let mut d = Document { file: Vec::new(), offsets: Vec::new(), next: 5, spaces: Vec::new(), states: Vec::new(), patterns: Vec::new(), shadings: Vec::new(), images: Vec::new(), images_written: 0, forms: 0, grouped: false, transfers: Vec::new(), queue: Default::default(), resources: &page.resources, profile: &|_| Ok(Vec::new()) };
        d.content(&page.items, false).map(|c| c.0)
    }

    /// With an Info dictionary's entries and more in its trailer.
    fn pdf_with(content: &str, resources: &str, info: &str, trailer: &str) -> Vec<u8> {
        pdf_of(content, resources, info, trailer, &[])
    }

    /// With forms, by their dictionaries' entries and content: objects 6 on.
    fn pdf_of(content: &str, resources: &str, info: &str, trailer: &str, forms: &[(&str, &str)]) -> Vec<u8> {
        let mut objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 32 32] /Contents 4 0 R /Resources << {resources} >> >>"),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
            format!("<< {info} >>"),
        ];
        objects.extend(forms.iter().map(|(entries, content)| format!("<< /Type /XObject /Subtype /Form {entries} /Length {} >>\nstream\n{content}\nendstream", content.len())));
        file_of(&objects.into_iter().map(String::into_bytes).collect::<Vec<_>>(), trailer)
    }

    fn file_of(objects: &[Vec<u8>], trailer: &str) -> Vec<u8> {
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, o) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(&[format!("{} 0 obj\n", i + 1).as_bytes(), o, b"\nendobj\n"].concat());
        }
        let xref = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
        for o in offsets {
            out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R {trailer} >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).as_bytes());
        out
    }

    const ALPHA: &str = "/ExtGState << /A << /ca 0.5 >> /B << /ca 1 >> /S << /CA 0.25 >> /D << /CA 0.25 /ca 0.75 >> >>";

    /// `objects_in`, as text.
    fn objects_of(file: &[u8]) -> Vec<String> {
        objects_in(file).into_iter().map(|(dict, stream)| dict + &String::from_utf8_lossy(&stream).replace('\n', " ")).collect()
    }

    /// A file's objects but the catalog, the pages and the Info, streams
    /// inflated, without their lengths and the profiles' data.
    fn objects_in(file: &[u8]) -> Vec<(String, Vec<u8>)> {
        let find = |from: usize, what: &[u8]| file[from..].windows(what.len()).position(|w| w == what).map(|i| from + i);
        let mut out = Vec::new();
        let mut at = 0;
        while let Some(start) = find(at, b" 0 obj\n") {
            let number = file[..start].iter().rposition(|b| !b.is_ascii_digit()).map_or(0, |i| i + 1);
            let end = find(start, b"\nendobj").unwrap();
            at = end;
            let body = &file[start + 7..end];
            let split = body.windows(8).position(|w| w == b"\nstream\n");
            let dict = String::from_utf8_lossy(&body[..split.unwrap_or(body.len())]).replace('\n', " ");
            if ["/Producer", "/Type /Catalog", "/Type /Pages"].iter().any(|k| dict.contains(k)) || dict.split_whitespace().count() == 2 {
                continue;
            }
            let words: Vec<&str> = dict.split_whitespace().collect();
            let skip = words.iter().position(|w| *w == "/Length").unwrap_or(words.len());
            let dict = words.iter().enumerate().filter(|(i, _)| *i != skip && *i != skip + 1).map(|(_, w)| *w).collect::<Vec<_>>().join(" ");
            let stream = split.map_or(Vec::new(), |i| {
                if dict.contains("/N ") {
                    return b" [icc]".to_vec();
                }
                if dict.contains("/DCTDecode") {
                    return body[i + 8..].strip_suffix(b"\nendstream").unwrap().to_vec();
                }
                let (packed, mut plain) = (&body[i + 8..], vec![0u8; 1 << 16]);
                let mut n = plain.len() as libz_sys::uLongf;
                // SAFETY: both buffers have the lengths given.
                assert_eq!(unsafe { libz_sys::uncompress(plain.as_mut_ptr(), &mut n, packed.as_ptr(), packed.len() as libz_sys::uLong) }, libz_sys::Z_OK);
                [b" [", &plain[..n as usize], b"]"].concat()
            });
            out.push((format!("{} {dict}", String::from_utf8_lossy(&file[number..start])), stream));
        }
        out
    }

    /// A gradient's function in parts that names itself, there or in an array, is
    /// refused: hayro
    /// follows no reference to an object it is inside of, so reading one ends.
    #[test]
    fn functions_that_name_themselves_are_refused() {
        for parts in ["[5 0 R 5 0 R]", "[[5 0 R] [5 0 R]]"] {
            let file = file_of(
                &[
                    "<< /Type /Catalog /Pages 2 0 R >>".into(),
                    "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Contents 4 0 R /Resources << /Shading << /S << /ShadingType 2 /ColorSpace /DeviceGray /Coords [0 0 9 0] /Function 5 0 R >> >> >> >>".into(),
                    "<< /Length 5 >>\nstream\n/S sh\nendstream".into(),
                    format!("<< /FunctionType 3 /Domain [0 1] /Functions {parts} /Bounds [0.5] /Encode [0 1 0 1] >>").into_bytes(),
                ],
                "",
            );
            assert!(read(&file).is_err_and(|e| e.contains("a gradient's function of this kind")), "{parts}");
        }
    }

    /// Pages of ours with gradients, groups and masks (data/pdf_gradients.txt),
    /// with images (data/pdf_images.txt), and that end inside a pixel
    /// (data/pdf_page_edges.txt), and JPEGs (data/pdf_photos.txt), drawn and written as CoreGraphics does on macOS 27.2.
    #[test]
    fn pages_are_coregraphics_s() {
        use sha2::{Digest, Sha256};
        let bytes = |line: &str| {
            let mut parts = line.split('\\');
            let mut out = parts.next().unwrap().as_bytes().to_vec();
            for part in parts {
                let (byte, rest) = match part.strip_prefix('n') {
                    Some(rest) => (b'\n', rest),
                    None => (u8::from_str_radix(&part[1..3], 16).unwrap(), &part[3..]),
                };
                out.push(byte);
                out.extend_from_slice(rest.as_bytes());
            }
            out
        };
        let mut wrong = Vec::new();
        let pages: Vec<&str> = [include_str!("../data/pdf_gradients.txt"), include_str!("../data/pdf_images.txt"), include_str!("../data/pdf_page_edges.txt"), include_str!("../data/pdf_photos.txt")].into_iter().flat_map(|f| f.split("\n\n").skip(1)).collect();
        for page in &pages {
            let mut lines = page.lines();
            let name = lines.next().unwrap();
            let &[kind, _, scale, want] = &name.split(' ').collect::<Vec<_>>()[..] else { panic!("{name}") };
            let first = ["<< /Type /Catalog /Pages 2 0 R >>", "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"];
            let file = file_of(&first.into_iter().chain(lines).map(bytes).collect::<Vec<_>>(), "");
            let read = read(&file).unwrap_or_else(|e| panic!("{name}: {e}"));
            let digest = if kind == "drawn" {
                let scale: f64 = scale.parse().unwrap();
                let pixels = |points: f64| crate::vector::pixels(crate::vector::Kind::Pdf, points, scale) as usize;
                let fills = fills(&file, scale).unwrap_or_else(|| panic!("{name}: not drawn")).0;
                let (drawn, sure) = crate::vector::draw_fills(&fills, scale, None, false, pixels(read.size.0), pixels(read.size.1));
                assert!(sure, "{name}");
                Sha256::digest(&drawn)
            } else {
                let written = read.write(&[], &Default::default(), &|_| Ok(Vec::new())).unwrap_or_else(|e| panic!("{name}: {e}"));
                let mut lines: Vec<_> = objects_in(&written).into_iter().map(|(dict, stream)| [dict.into_bytes(), stream].concat()).collect();
                // The table's lines, and which are of no object.
                let table = String::from_utf8_lossy(&written[written.windows(6).rposition(|w| w == b"\nxref\n").unwrap() + 1..]).into_owned();
                let table: Vec<&str> = table[..table.find("trailer").unwrap()].lines().skip(1).collect();
                lines.push(format!("{} {:?}", table.len(), (0..table.len()).filter(|i| table[*i].starts_with("0000000000 00000")).collect::<Vec<_>>()).into_bytes());
                Sha256::digest(lines.join(&b'\n'))
            };
            if digest.iter().map(|b| format!("{b:02x}")).collect::<String>() != want {
                wrong.push(name);
            }
        }
        assert!(wrong.is_empty(), "{} of {}: {wrong:#?}", wrong.len(), pages.len());
    }

    /// A gradient's pixel that the last bits decide is warned of, not refused:
    /// of this page of ours Xcode 27.2 has four pixels a level off. Not one of
    /// a single grey.
    #[test]
    fn a_gradient_s_close_calls_are_warned_of() {
        let page = |[first, last]: [&str; 2]| {
            file_of(
                &[
                    "<< /Type /Catalog /Pages 2 0 R >>",
                    "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 86 58] /Contents 4 0 R /Resources << /Shading << /S 5 0 R >> >> >>",
                    "<< /Length 91 >>\nstream\nq 62.29 4.387 m 84.257 29.932 l 35.554 56.383 l 5.963 41.295 l 5.333 40.391 l h W n /S sh Q\nendstream",
                    &format!("<< /ShadingType 2 /ColorSpace /DeviceGray /Coords [27.6096 9.8874 27.6096 56.8828] /Domain [0 1] /Extend [true true] /Function << /FunctionType 3 /Domain [0 1] /Functions [<< /FunctionType 2 /Domain [0 1] /C0 [{first}] /C1 [1] /N 1 >> << /FunctionType 2 /Domain [0 1] /C0 [1] /C1 [{last}] /N 1 >>] /Bounds [0.359] /Encode [0 1 0 1] >> >>"),
                ]
                .map(|o| o.as_bytes().to_vec()),
                "",
            )
        };
        for (greys, want) in [(["0.104", "0"], true), (["1", "1"], false)] {
            let mut close = false;
            let (_, _, exact) = crate::vector::render(crate::vector::Kind::Pdf, &page(greys), (86.0, 58.0), 2.0, (172, 116), &mut close).unwrap();
            assert!(exact && close == want, "{greys:?}");
        }
    }

    /// A JPEG is drawn at every size, and stored as it is; what wasn't measured is
    /// refused.
    #[test]
    fn jpegs_are_drawn_and_kept() {
        let j = crate::photo::tests::plain(32, 16);
        let with = |content: &str, entries: &str, j: &[u8]| {
            let stream = |dict: &str, bytes: &[u8]| [format!("<< {dict} /Length {} >>\nstream\n", bytes.len()).as_bytes(), bytes, b"\nendstream"].concat();
            file_of(
                &[
                    b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
                    b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
                    b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 32 16] /Contents 4 0 R /Resources << /ExtGState << /H << /ca 0.5 >> >> /XObject << /I 5 0 R /G 6 0 R >> >> >>".to_vec(),
                    stream("", content.as_bytes()),
                    stream(&format!("/Type /XObject /Subtype /Image /Width 32 /Height 16 /BitsPerComponent 8 /Filter /DCTDecode {entries}"), j),
                    stream("/Type /XObject /Subtype /Form /BBox [0 0 32 16] /Group << /S /Transparency >> /Resources << /XObject << /I 5 0 R >> >>", b"32 0 0 16 0 0 cm /I Do"),
                    stream("/Type /XObject /Subtype /Image /Width 32 /Height 16 /BitsPerComponent 8 /ColorSpace /DeviceGray /Filter /FlateDecode", &crate::image::zlib_level_1(&[128; 512])),
                ],
                "",
            )
        };
        let file = |content: &str, entries: &str| with(content, entries, &j);
        let (whole, grey) = ("32 0 0 16 0 0 cm /I Do", "/ColorSpace /DeviceGray");
        // The sizes drawn from.
        let drawn = |content: &str, entries: &str, scale: f64| Some(fills(&file(content, entries), scale)?.0[0].image.as_ref()?.0.width);
        for (content, scale, width) in [(whole, 1.0, 32), (whole, 3.0, 32), (whole, 0.51, 32), (whole, 0.5, 16), (whole, 0.25, 8), (whole, 0.1, 4), ("16 0 0 16 0 0 cm /I Do", 1.0, 32), ("-16 0 0 8 16 0 cm /I Do", 1.0, 16), ("0 0 9 9 re W n 8 0 0 4 0 0 cm /I Do", 1.0, 8), ("/H gs 32 0 0 16 0 1 cm /I Do", 1.0, 32)] {
            assert_eq!(drawn(content, grey, scale), Some(width), "{content} at {scale}");
        }
        let stored = read(&file(whole, grey)).unwrap().write(&[], &Default::default(), &|_| Ok(Vec::new())).unwrap();
        assert!(objects_in(&stored).iter().any(|(dict, stream)| dict.contains("/DCTDecode") && *stream == j));
        // With a profile of its own it's drawn too, but not stored.
        let own = [&j[..2], &[0xff, 0xe2, 0, 18], b"ICC_PROFILE\0\x01\x01ab", &j[2..]].concat();
        let own = with(whole, grey, &own);
        assert!(fills(&own, 1.0).is_some() && rewrite(&own).is_err_and(|e| e.contains("a colour profile of its own")));
        // In a group, and with a mask where it's made smaller.
        assert_eq!(drawn("/G Do", grey, 1.0), None);
        let masked = "/ColorSpace /DeviceGray /SMask 7 0 R";
        assert!(drawn(whole, masked, 1.0).is_some() && drawn(whole, masked, 0.5).is_none());
        for entries in ["/ColorSpace /DeviceRGB", "/ColorSpace /DeviceGray /Interpolate true", "/ColorSpace /DeviceGray /Decode [1 0]", "/ColorSpace [/CalGray << /WhitePoint [1 1 1] >>]", "/ColorSpace /DeviceGray /DecodeParms << /ColorTransform 0 >>"] {
            assert!(read(&file(whole, entries)).is_err(), "{entries}");
        }
    }

    /// What is painted through a mask and the very rectangle something went
    /// through before without one isn't drawn, as the clip counts again then;
    /// so too after something beside the page.
    #[test]
    fn a_clip_counts_again_through_a_mask() {
        let group = "/BBox [0 0 32 32] /Group << /S /Transparency >> /Resources << >>";
        let drawn = |content: &str| {
            let resources = "/ExtGState << /M << /SMask << /S /Alpha /G 6 0 R >> >> /N << /SMask /None >> >> /XObject << /F 7 0 R /B 8 0 R >>";
            fills(&pdf_of(content, resources, "", "", &[(group, "0 g 4 4 20 9 re f"), (group, "1 0 0 rg 4 4 m 28 6 l 9 27 l h f"), (group, "1 0 0 rg 40 4 9 9 re f")]), 1.0).is_some()
        };
        let clip = |c: &str, what: &str| format!("q {c} re W n {what} Q ");
        let (part, whole, masked) = ("2.3 3.7 20.6 19.9", "2 3 20 19", "/M gs 1 0 0 rg 4 4 m 28 6 l 9 27 l h f");
        for before in ["/F Do", "/B Do", "0 g 0 0 9 9 re f", "/N gs /F Do"] {
            for after in [masked, "/M gs /F Do"] {
                assert!(!drawn(&(clip(part, before) + &clip(part, after))), "{before}, {after}");
                assert!(drawn(&(clip(whole, before) + &clip(whole, after))), "{before}, {after}");
                assert!(drawn(&(clip(part, before) + "0 g 0 0 2 2 re f " + &clip(part, after))), "{before}, {after}");
            }
        }
        assert!(drawn(&(clip(part, "/M gs /F Do") + &clip(part, masked))));
    }

    /// A shape in a group beside the clip it goes through, on a pixel of the
    /// clip's: CoreGraphics leaves a trace there, so it isn't drawn.
    #[test]
    fn a_shape_just_beside_its_clip_in_a_group() {
        let group = "/BBox [0 0 32 32] /Group << /S /Transparency >> /Resources << >>";
        let drawn = |content: &str| fills(&pdf_of("/F Do", "/XObject << /F 6 0 R >>", "", "", &[(group, content)]), 1.0).is_some();
        let shape = "8 21.5 m 8.75 17.5 l 9 10.75 l 3.75 9.75 l h f";
        assert!(!drawn(&format!("5.5 21.75 6.25 8.5 re W n {shape}")));
        assert!(drawn(&format!("5.5 22 6.25 8.5 re W n {shape}")));
        assert!(drawn(&format!("5.5 21.25 6.25 8.5 re W n {shape}")));
    }

    /// Forms, groups and soft masks as CoreGraphics writes them, on macOS
    /// 27.2.
    #[test]
    fn forms_and_masks_are_coregraphics_s() {
        type Case<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)], &'a [&'a str]);
        let cases: &[Case<'_>] = &[
            ("/F Do",
             "/XObject << /F 6 0 R >>",
             &[("/BBox [0 0 20 20] /Matrix [1 0 0 1 4 4] /Resources << >>", "1 0 0 rg 0 0 24 10 re f")],
             &["4 << /Filter /FlateDecode >> [q Q q 4 4 20 20 re W n /Cs1 cs 1 0 0 sc 4 4 24 10 re f Q]",
               "1 << /Type /Page /Parent 2 0 R /Resources 3 0 R /Contents 4 0 R >>",
               "3 << /ProcSet [ /PDF ] /ColorSpace << /Cs1 5 0 R >> >>",
               "6 << /N 3 /Alternate /DeviceRGB /Filter /FlateDecode >> [icc]",
               "5 [ /ICCBased 6 0 R ]"]),
            ("/A gs /F Do",
             "/ExtGState << /A << /ca 0.5 >> >> /XObject << /F 6 0 R >>",
             &[("/BBox [2 2 30 30] /Group << /Type /Group /S /Transparency /I true >> /Resources << >>", "1 0 0 rg 4 4 12 12 re f 0 0 1 rg 10 10 12 12 re f")],
             &["4 << /Filter /FlateDecode >> [q Q q /Gs1 gs /Fm1 Do Q]",
               "1 << /Type /Page /Parent 2 0 R /Resources 3 0 R /Contents 4 0 R >>",
               "3 << /ProcSet [ /PDF ] /ExtGState << /Gs1 7 0 R >> /XObject << /Fm1 6 0 R >> >>",
               "6 << /Type /XObject /Subtype /Form /FormType 1 /BBox [4 4 22 22] /Resources 5 0 R /Group << /S /Transparency /CS 8 0 R /I true /K false >> /Filter /FlateDecode >> [q Q q 2 2 28 28 re W n /Cs2 cs 1 0 0 sc 4 4 12 12 re f /Cs2 cs 0 0 1 sc 10 10 12 12 re f Q]",
               "5 << /ProcSet [ /PDF ] /ColorSpace << /Cs2 9 0 R >> >>",
               "7 << /Type /ExtGState /ca 0.5 >>",
               "10 << /N 3 /Alternate /DeviceRGB /Filter /FlateDecode >> [icc]",
               "8 [ /ICCBased 10 0 R ]",
               "11 << /N 3 /Alternate /DeviceRGB /Filter /FlateDecode >> [icc]",
               "9 [ /ICCBased 11 0 R ]"]),
            ("/F Do 0 g 1 1 3 3 re f",
             "/XObject << /F 6 0 R >>",
             &[("/BBox [0 0 32 32] /Group << /Type /Group /S /Transparency /CS /DeviceRGB /K true >> /Resources << /XObject << /G 7 0 R >> /ExtGState << /H << /ca 0.25 >> >> >>", "q 2 0 0 2 1 1 cm /H gs /G Do Q"), ("/BBox [0 0 8 8] /Group << /Type /Group /S /Transparency >> /Resources << >>", "0 1 0 rg 1 1 m 6 1 l 3 6 l h f")],
             &["4 << /Filter /FlateDecode >> [q Q q /Fm1 Do 1 1 3 3 re f Q]",
               "1 << /Type /Page /Parent 2 0 R /Resources 3 0 R /Contents 4 0 R >>",
               "3 << /ProcSet [ /PDF ] /XObject << /Fm1 6 0 R >> >>",
               "6 << /Type /XObject /Subtype /Form /FormType 1 /BBox [3 3 13 13] /Resources 5 0 R /Group << /S /Transparency /CS 7 0 R /I true /K false >> /Filter /FlateDecode >> [q Q q 0 0 32 32 re W n /Gs1 gs /Fm2 Do Q]",
               "5 << /ProcSet [ /PDF ] /ExtGState << /Gs1 10 0 R >> /XObject << /Fm2 9 0 R >> >>",
               "9 << /Type /XObject /Subtype /Form /FormType 1 /BBox [3 3 13 13] /Resources 8 0 R /Group << /S /Transparency /CS 7 0 R /I true /K false >> /Filter /FlateDecode >> [q Q q 1 1 16 16 re W n /Cs1 cs 0 1 0 sc 3 3 m 13 3 l 7 13 l h f Q]",
               "8 << /ProcSet [ /PDF ] /ColorSpace << /Cs1 7 0 R >> >>",
               "10 << /Type /ExtGState /ca 0.25 >>",
               "11 << /N 3 /Alternate /DeviceRGB /Filter /FlateDecode >> [icc]",
               "7 [ /ICCBased 11 0 R ]"]),
            ("/M gs 1 0 0 rg 2 2 28 28 re f",
             "/ExtGState << /M << /SMask << /S /Luminosity /G 6 0 R >> >> >>",
             &[("/BBox [0 0 32 32] /Group << /Type /Group /S /Transparency /CS /DeviceGray >> /Resources << >>", "1 g 4 4 m 28 4 l 16 28 l h f")],
             &["4 << /Filter /FlateDecode >> [q Q q /Cs1 cs 1 0 0 sc /Gs1 gs 2 2 28 28 re f Q]",
               "1 << /Type /Page /Parent 2 0 R /Resources 3 0 R /Contents 4 0 R >>",
               "3 << /ProcSet [ /PDF ] /ColorSpace << /Cs1 5 0 R >> /ExtGState << /Gs1 6 0 R >> >>",
               "6 << /Type /ExtGState /SMask << /G 8 0 R /S /Luminosity /BC [ 0 ] >> >>",
               "9 << /N 3 /Alternate /DeviceRGB /Filter /FlateDecode >> [icc]",
               "5 [ /ICCBased 9 0 R ]",
               "8 << /Type /XObject /Subtype /Form /FormType 1 /Resources 7 0 R /BBox [0 0 32 32] /Group << /S /Transparency /CS 10 0 R /I true /K false >> /Filter /FlateDecode >> [q Q q /Cs3 cs 1 sc 4 4 m 28 4 l 16 28 l h f Q]",
               "7 << /ProcSet [ /PDF ] /ColorSpace << /Cs3 10 0 R >> >>",
               "11 << /N 1 /Alternate /DeviceGray /Filter /FlateDecode >> [icc]",
               "10 [ /ICCBased 11 0 R ]"]),
            ("q /M gs /F Do Q 0 0 1 rg 1 1 3 3 re f",
             "/ExtGState << /M << /SMask << /S /Alpha /G 6 0 R >> >> >> /XObject << /F 7 0 R >>",
             &[("/BBox [0 0 32 32] /Group << /Type /Group /S /Transparency >> /Resources << >>", "0 g 8 8 16 16 re f"), ("/BBox [0 0 32 32] /Group << /Type /Group /S /Transparency >> /Resources << >>", "1 0 0 rg 4 4 20 20 re f")],
             &["4 << /Filter /FlateDecode >> [q Q q /Gs1 gs /Fm1 Do /Cs1 cs 0 0 1 sc /Gs2 gs 1 1 3 3 re f Q]",
               "1 << /Type /Page /Parent 2 0 R /Resources 3 0 R /Contents 4 0 R >>",
               "3 << /ProcSet [ /PDF ] /ColorSpace << /Cs1 7 0 R >> /ExtGState << /Gs1 8 0 R /Gs2 9 0 R >> /XObject << /Fm1 6 0 R >> >>",
               "6 << /Type /XObject /Subtype /Form /FormType 1 /BBox [4 4 24 24] /Resources 5 0 R /Group << /S /Transparency /CS 10 0 R /I true /K false >> /Filter /FlateDecode >> [q Q q 0 0 32 32 re W n /Cs1 cs 1 0 0 sc 4 4 20 20 re f Q]",
               "5 << /ProcSet [ /PDF ] /ColorSpace << /Cs1 7 0 R >> >>",
               "8 << /Type /ExtGState /SMask << /G 12 0 R /S /Alpha >> >>",
               "9 << /Type /ExtGState /SMask /None >>",
               "13 << /N 3 /Alternate /DeviceRGB /Filter /FlateDecode >> [icc]",
               "7 [ /ICCBased 13 0 R ]",
               "14 << /N 3 /Alternate /DeviceRGB /Filter /FlateDecode >> [icc]",
               "10 [ /ICCBased 14 0 R ]",
               "12 << /Type /XObject /Subtype /Form /FormType 1 /Resources 11 0 R /BBox [0 0 32 32] /Group << /S /Transparency /CS /DeviceGray /I true /K false >> /Filter /FlateDecode >> [q Q q 8 8 16 16 re f Q]",
               "11 << /ProcSet [ /PDF ] >>"]),
        ];
        for (content, resources, forms, want) in cases {
            let file = read(&pdf_of(content, resources, "", "", forms)).unwrap().write(&[], &["0".repeat(32), "0".repeat(32)], &|_| Ok(vec![0; 9])).unwrap();
            assert_eq!(objects_of(&file), *want, "{content}");
        }
    }

    /// Blend modes as CoreGraphics writes them, on macOS 27.2: a page that
    /// blends is one group, and the mode follows the alpha and the mask.
    #[test]
    fn blend_modes_are_coregraphics_s() {
        let states = "/ExtGState << /H << /ca 0.5 >> /M << /BM /Multiply >> /O << /BM [/Overlay] >> /N << /BM /Normal >> >>";
        let group = "/BBox [0 0 32 32] /Group << /S /Transparency >> /Resources << /ExtGState << /M << /BM /Multiply >> >> >>";
        let written = |content: &str, resources: &str, forms: &[(&str, &str)]| {
            let file = read(&pdf_of(content, resources, "", "", forms)).unwrap().write(&[], &["0".repeat(32), "0".repeat(32)], &|_| Ok(vec![0; 9])).unwrap();
            objects_of(&file).into_iter().filter(|o| o.contains(">> [") && !o.contains("[icc]") || o.contains("/BM")).collect::<Vec<_>>()
        };
        let whole = |contents: &str| ["4 << /Filter /FlateDecode >> [q Q q /Fm1 Do Q]".to_string(), format!("6 << /Type /XObject /Subtype /Form /FormType 1 /BBox [1 1 15 15] /Resources 5 0 R /Group << /S /Transparency /CS 7 0 R /I true /K false >> /Filter /FlateDecode >> [q Q q 0 0 32 32 re W n {contents} Q]")];
        let page = written("1 0 0 rg 2 2 9 9 re f /H gs /M gs 4 4 9 9 re f /O gs 6 6 9 9 re f /N gs 1 1 3 3 re f", states, &[]);
        assert_eq!(page[..2], whole("/Cs2 cs 1 0 0 sc 2 2 9 9 re f /Cs2 cs 1 0 0 sc /Gs1 gs /Gs2 gs 4 4 9 9 re f /Gs3 gs 6 6 9 9 re f /Gs4 gs 1 1 3 3 re f"));
        assert_eq!(page[2..], ["10 << /Type /ExtGState /BM /Multiply >>", "11 << /Type /ExtGState /BM /Overlay >>", "12 << /Type /ExtGState /BM /Normal >>"]);
        // A group that blends within itself leaves the page as it is.
        let inside = written("1 0 0 rg 1 1 14 14 re f /F Do", "/XObject << /F 6 0 R >>", &[(group, "/M gs 0 1 0 rg 4 4 9 9 re f")]);
        assert!(inside[0].ends_with("re f Q q /Fm1 Do Q]") && inside.iter().filter(|o| o.contains("/Form")).count() == 1, "{inside:?}");
    }

    /// In a group, a clip that leaves the box of the one before is refused:
    /// Xcode writes it again in some pages and not in others.
    #[test]
    fn clips_that_leave_the_same_box_are_refused() {
        let group = "/BBox [0 0 8 23] /Group << /S /Transparency >> /Resources << >>";
        let error = |content: &str| read(&pdf_of("/F Do", "/XObject << /F 6 0 R >>", "", "", &[(group, content)])).and_then(|p| p.write(&[], &["0".repeat(32), "0".repeat(32)], &|_| Ok(vec![0; 9]))).err();
        let clips = |second: &str| error(&format!("q 4 -1 15 28 re W n 0 6 9 9 re f Q q {second} re W n 1 0 0 rg 3 5 8 2 re f Q"));
        assert!(clips("4 -2 12 31").unwrap().starts_with("clips in a PDF's group that leave the same box"));
        assert_eq!(clips("5 -2 12 31"), None);
    }

    /// What isn't known of blend modes is refused.
    #[test]
    fn other_blend_modes_are_refused() {
        let error = |content: &str, state: &str, forms: &[(&str, &str)]| read(&pdf_of(content, &format!("/ExtGState << /M << {state} >> >> /XObject << /F 6 0 R >>"), "", "", forms)).err();
        let form = ("/BBox [0 0 32 32] /Resources << >>", "0 0 9 9 re f");
        let group = ("/BBox [0 0 32 32] /Group << /S /Transparency >> /Resources << >>", "0 0 9 9 re f");
        let blended = "0 0 9 9 re f /M gs /F Do";
        assert_eq!(error(blended, "/BM /Multiply", &[group]), None);
        assert_eq!(error(blended, "/BM /Normal", &[form]), None);
        // The page has a mode it doesn't paint with, or is of 32.5 points.
        assert!(error("0 0 9 9 re f /F Do", "/BM /Multiply", &[group]).unwrap().starts_with("a PDF page whose resources have a blend mode"));
        let page = String::from_utf8(pdf_of("/M gs 0 0 9 9 re f", "/ExtGState << /M << /BM /Multiply >> >>", "", "", &[])).unwrap();
        assert!(read(page.as_bytes()).is_ok());
        assert!(read(page.replace("/MediaBox [0 0 32 32]", "/MediaBox [0 0 9.5 9]").as_bytes()).err().unwrap().starts_with("a blend mode on a PDF page of other than whole points"));
        assert!(error(blended, "/BM /Screen", &[group]).unwrap().starts_with("this blend mode in a PDF"));
        assert!(error(blended, "/BM [/Multiply /Overlay]", &[group]).unwrap().starts_with("this blend mode in a PDF"));
        assert!(error(blended, "/BM /Multiply", &[form]).unwrap().starts_with("a form blended without a group"));
    }

    /// Where CoreGraphics breaks the lines of a group's and a mask's
    /// dictionary, on macOS 27.2.
    #[test]
    fn lines_break_as_coregraphics_s() {
        for want in [
            "<< /Type /XObject /Subtype /Form /FormType 1 /Resources 7 0 R /BBox [0 0 12.07 13.8957]\n/Matrix [6.181 1.241 6.70354 7.86 8.76 8.0283] /Group << /S /Transparency \n/CS /DeviceGray /I true /K false >> /Length 26 /Filter /FlateDecode >>",
            "<< /Type /XObject /Subtype /Form /FormType 1 /Resources 7 0 R /BBox [0 0 17.49 9.9]\n/Matrix [1.2 0 4.89 1.2884 6.4983 9.69655] /Group << /S /Transparency /CS /DeviceGray\n/I true /K false >> /Length 26 /Filter /FlateDecode >>",
            "<< /Type /XObject /Subtype /Form /FormType 1 /Resources 7 0 R /BBox [0 0 10 16]\n/Matrix [6.51366 9 0 9 3 9.44] /Group << /S /Transparency /CS /DeviceGray /I\ntrue /K false >> /Length 26 /Filter /FlateDecode >>",
            "<< /Type /XObject /Subtype /Form /FormType 1 /Resources 7 0 R /BBox [0 0 13.696 11.31]\n/Matrix [7 5 0 7.65278 1 2] /Group << /S /Transparency /CS 10 0 R /I true /K\nfalse >> /Length 26 /Filter /FlateDecode >>",
            "<< /Type /XObject /Subtype /Form /FormType 1 /Resources 7 0 R /BBox [0 0 12 16.3059]\n/Matrix [4.5938 0 0.9497 1.8 1.555 3.1257] /Group << /S /Transparency /CS 10 0 R\n/I true /K false >> /Length 26 /Filter /FlateDecode >>",
            "<< /Type /XObject /Subtype /Form /FormType 1 /Resources 7 0 R /BBox [0 0 16.549 14.97]\n/Matrix [2.74 2 0 9 5 4] /Group << /S /Transparency /CS 10 0 R /I true /K false\n>> /Length 26 /Filter /FlateDecode >>",
            "<< /Type /XObject /Subtype /Form /FormType 1 /Resources 7 0 R /BBox [0 0 17 17.8188]\n/Matrix [3.88 0 0 7.6 6.064 4.5] /Group << /S /Transparency /CS 10 0 R /I true\n/K false >> /Length 26 /Filter /FlateDecode >>",
            "<< /Type /XObject /Subtype /Form /FormType 1 /BBox [1 1 12.535 17] /Resources\n5 0 R /Group << /S /Transparency /CS 7 0 R /I true /K false >> /Length 44\n/Filter /FlateDecode >>",
            "<< /Type /XObject /Subtype /Form /FormType 1 /Resources 7 0 R /BBox [0 0 15.474 10.813]\n/Group << /S /Transparency /CS 10 0 R /I true /K false >> /Length 26 /Filter\n/FlateDecode >>",
        ] {
            // (A box, a matrix and a reference are one token each.)
            let mut depth = 0;
            let text: String = want.replace(" \n", " ").replace('\n', " ").chars().map(|c| {
                depth += i32::from(c == '[') - i32::from(c == ']');
                if c == ' ' && depth > 0 { JOINED } else { c }
            }).collect();
            let text = text.replace("/Matrix [", &format!("/Matrix{JOINED}[")).replace(" 0 R", &format!("{JOINED}0{JOINED}R"));
            assert_eq!(wrap(&text), want);
        }
    }

    /// A group's file needs the Mac's Generic RGB profile, and an archive
    /// without it gets an error that says so.
    #[test]
    fn a_missing_profile_is_named() {
        let sdks = std::env::temp_dir().join(format!("actool-profiles-{}", std::process::id()));
        let profiles = sdks.join("Toolchains/XcodeDefault.xctoolchain/usr/share/colorsync");
        std::fs::create_dir_all(&profiles).unwrap();
        for name in ["srgb.icc", "generic_gray_gamma_2_2.icc"] {
            std::fs::write(profiles.join(name), [0; 9]).unwrap();
        }
        let write = |content: &str| {
            let page = pdf_of(content, "/XObject << /F 6 0 R >>", "", "", &[("/BBox [0 0 9 9] /Group << /S /Transparency >> /Resources << >>", "1 0 0 rg 1 1 3 3 re f")]);
            read(&page).unwrap().write(&[], &["0".repeat(32), "0".repeat(32)], &|space| profile_in(&sdks, space))
        };
        let (plain, group) = (write("1 0 0 rg 1 1 3 3 re f"), write("/F Do"));
        std::fs::write(profiles.join("generic_rgb.icc"), [0; 9]).unwrap();
        let whole = write("/F Do");
        std::fs::remove_dir_all(&sdks).unwrap();
        assert!(plain.is_ok() && whole.is_ok());
        let error = group.unwrap_err();
        assert!(error.starts_with("a PDF that needs the Mac's colour profile `Generic RGB Profile.icc`, which this SDK archive lacks"), "{error}");
    }

    /// Colours under an alpha near a half, as CoreGraphics draws them.
    #[test]
    fn colours_are_in_single_precision() {
        for (red, alpha, byte) in [(0.5588235, 0.2, 29), (0.2124183, 0.6, 33), (0.2990196, 0.4, 31), (0.1495098, 0.8, 31)] {
            let page = pdf(&format!("/A gs {red} 0 1 rg 0 0 4 4 re f"), &format!("/ExtGState << /A << /ca {alpha} >> >>"));
            assert_eq!(fills(&page, 1.0).unwrap().0[0].colour[0], byte);
        }
        assert!(fills(&pdf("0.5 g 0 0 4 4 re f", ""), 1.0).is_some());
        assert!(fills(&pdf("0.0450980 g 0 0 4 4 re f", ""), 1.0).is_none());
    }

    /// A rectangle clipped to after one around it isn't drawn where that one's
    /// side shows in it, and is after a painting without a clip or through a
    /// rectangle beside it.
    #[test]
    fn clips_one_after_another() {
        let drawn = |content: &str| fills(&pdf(content, ""), 1.0).is_some();
        let first = "q 2 2 9.25 9.25 re W n 0 0 20 20 re f Q ";
        let within = "q 3 3 8 8.1 re W n 0 0 20 20 re f Q ";
        assert!(drawn(first) && drawn(within) && drawn(&format!("{within}{first}")));
        assert!(!drawn(&format!("{first}{within}")));
        assert!(!drawn("q 2 2 9.25 9.25 re W n 0 0 20 20 re f 3 3 8 8.1 re W n 0 0 20 20 re f Q"));
        assert!(drawn(&format!("{first}q 4 4 3 3 re W n 0 0 20 20 re f Q ")));
        assert!(drawn(&format!("{first}20 20 2 2 re f {within}")));
        assert!(drawn(&format!("{first}q 9 9 20 20 re W n 0 0 30 30 re f Q {within}")));
        assert!(drawn(&format!("{first}{first}")));
    }

    /// Alphas as CoreGraphics' own redraw writes them.
    #[test]
    fn alphas_have_four_decimals() {
        let cases = [(0.54324, 0.5432), (0.54321, 0.5432), (0.0123, 0.0123), (0.012345, 0.0123), (0.12355, 0.1236), (0.10005, 0.1001), (0.99995, 1.0), (0.00012345, 0.0001), (0.000012345, 0.0), (0.5, 0.5)];
        for (alpha, written) in cases {
            assert_eq!((four_decimals(alpha), opacity(Some(alpha))), (written, Ok(alpha)));
        }
        // Written 0.327 as `0.32695`, 0.3269 as `0.3269500`.
        let halves = (0..10000).map(|n| f64::from(n * 10 + 5) / 1e5).filter(|&n| opacity(Some(n)).is_err()).count();
        assert!((1..5000).contains(&halves), "{halves}");
        assert!(opacity(Some(1.23456)).is_err() && opacity(None).is_err());
        let two = "/ExtGState << /A << /ca 0.54321 >> /B << /ca 0.54324 >> >>";
        let content = content_of(&pdf("/A gs 1 1 5 5 re f /B gs 2 2 5 5 re f", two)).unwrap();
        assert!(content.contains("/Gs1 gs") && !content.contains("/Gs2 gs"), "{content}");
    }

    /// Xcode 27.2's content streams for these pages.
    #[test]
    fn content_is_xcode_s() {
        let cases: &[(&str, &str, &str)] = &[
            ("0 0 1 rg 4 4 24 24 re f 1 0 0 rg 10 10 m 22 10 l 16 22 l h f", "",
             "q Q q /Cs1 cs 0 0 1 sc 4 4 24 24 re f /Cs1 cs 1 0 0 sc 10 10 m 22 10 l 16\n22 l h f Q"),
            ("0 g 1 1 30 30 re f", "", "q Q q 1 1 30 30 re f Q"),
            ("1 1 30 30 re n", "", "q Q"),
            ("0.123456789 0.5 0.25 rg 1.123456 2.5 29.987654 30.0001 re f", "",
             "q Q q /Cs1 cs 0.1234568 0.5 0.25 sc 1.123456 2.5 29.98765 30.0001 re f Q"),
            ("1 J 1 j 4 M [2 1] 0 d 3 w 0 0 1 RG 4 4 m 28 4 l 28 28 l S", "",
             "q Q q 3 w 1 J 1 j 4 M [ 2 1 ] 0 d /Cs1 CS 0 0 1 SC 4 4 m 28 4 l 28 28 l S\nQ"),
            ("q 2 0 0 2 0 0 cm 0 0 1 rg 1 1 10 10 re f Q", "", "q Q q /Cs1 cs 0 0 1 sc 2 2 20 20 re f Q"),
            ("0 1 0 rg 4 16 m 10 30 28 16 v 4 4 28 4 y h f", "",
             "q Q q /Cs1 cs 0 1 0 sc 4 16 m 4 16 10 30 28 16 c 4 4 28 4 28 4 c h f Q"),
            ("0 0 1 rg 2 2 28 28 re 8 8 16 16 re f*", "",
             "q Q q /Cs1 cs 0 0 1 sc 2 2 m 30 2 l 30 30 l 2 30 l h 8 8 m 24 8 l 24 24 l\n8 24 l h f* Q"),
            ("q 2 0 0 2 0 0 cm 3 w 1 0 0 RG 2 2 m 10 10 l S Q 3 w 2 20 m 30 20 l S", "",
             "q Q q 3 w /Cs1 CS 1 0 0 SC q 2 0 0 2 0 0 cm 2 2 m 10 10 l S Q /Cs2 CS 0 SC\n2 20 m 30 20 l S Q"),
            ("q 0 1 -1 0 32 0 cm 1 0 0 rg 2 2 10 10 re f Q", "", "q Q q /Cs1 cs 1 0 0 sc 20 2 10 10 re f Q"),
            ("q 1 0 0 -1 0 32 cm 1 0 0 rg 2 2 10 5 re f Q", "", "q Q q /Cs1 cs 1 0 0 sc 2 30 m 12 30 l 12 25 l 2 25 l h f Q"),
            // Read as 42083195 times 1e-6, and so on; from nine digits on as
            // the nearest double.
            ("0 0 1 rg 42.083195 2.6751135 m 4068.1175 -04.95296550000 l 7755.2445 -2.854817500000000000 l h f", "",
             "q Q q /Cs1 cs 0 0 1 sc 42.08319 2.675113 m 4068.118 -4.952966 l 7755.245 -2.854817\nl h f Q"),
            // Four lines that are a rectangle are written as one, mirrored
            // or not, and a `re` of negative size; not without its `h`, with a
            // fifth corner or a hair off.
            (".2 .4 .6 rg 4 5 m 4 17 l 31 17 l 31 5 l h f", "", "q Q q /Cs1 cs 0.2 0.4 0.6 sc 4 5 27 12 re f Q"),
            ("q 1 0 0 -1 0 30 cm .2 .4 .6 rg 4 5 m 31 5 l 31 17 l 4 17 l h f Q", "", "q Q q /Cs1 cs 0.2 0.4 0.6 sc 4 13 27 12 re f Q"),
            ("q 1 0 0 -1 0 30 cm .2 .4 .6 rg 31 17 -27 -12 re f Q", "", "q Q q /Cs1 cs 0.2 0.4 0.6 sc 4 13 27 12 re f Q"),
            ("q 0 1 -1 0 38 2 cm .2 .4 .6 rg 31 17 m 4 17 l 4 5 l 31 5 l 31 17 l h W n .2 .3 .4 rg 0 0 40 38 re f Q", "",
             "q Q q 21 6 12 27 re W n /Cs1 cs 0.2 0.3 0.4 sc 0 2 38 40 re f Q"),
            (".2 .4 .6 rg 4 5 m 4 17 l 31 17 l 31 5 l 4 5 l f", "", "q Q q /Cs1 cs 0.2 0.4 0.6 sc 4 5 m 4 17 l 31 17 l 31 5 l 4 5 l f Q"),
            (".2 .4 .6 rg 4 5 m 4 11 l 4 17 l 31 17 l 31 5 l h f", "", "q Q q /Cs1 cs 0.2 0.4 0.6 sc 4 5 m 4 11 l 4 17 l 31 17 l 31 5 l h f Q"),
            (".2 .4 .6 rg 4 5 m 4 17 l 31 17.0000001 l 31 5 l h f", "", "q Q q /Cs1 cs 0.2 0.4 0.6 sc 4 5 m 4 17 l 31 17 l 31 5 l h f Q"),
            ("q 0.8660254 0.5 -0.5 0.8660254 16 4 cm 1 0 0 rg 0 0 10 10 re f Q", "",
             "q Q q /Cs1 cs 1 0 0 sc 16 4 m 24.66025 9 l 19.66025 17.66025 l 11 12.66025\nl h f Q"),
            ("q 2 2 20 20 re W n q 4 4 20 20 re W n 1 0 0 rg 0 0 32 32 re f Q 0 0 1 rg 0 0 32 32 re f Q 0 1 0 rg 1 1 2 2 re f", "",
             "q Q q 4 4 18 18 re W n /Cs1 cs 1 0 0 sc 0 0 32 32 re f Q q 2 2 20 20 re W\nn /Cs1 cs 0 0 1 sc 0 0 32 32 re f Q q /Cs1 cs 0 1 0 sc 1 1 2 2 re f Q"),
            ("/A gs 1 0 0 rg 1 1 5 5 re f /B gs 10 10 5 5 re f /A gs 20 20 5 5 re f", ALPHA,
             "q Q q /Cs1 cs 1 0 0 sc /Gs1 gs 1 1 5 5 re f /Cs1 cs 1 0 0 sc /Gs2 gs 10 10 5 5\nre f /Cs1 cs 1 0 0 sc /Gs1 gs 20 20 5 5 re f Q"),
            ("/D gs 1 0 0 rg 0 0 1 RG 4 4 20 20 re B", ALPHA,
             "q Q q /Cs1 cs 1 0 0 sc /Gs1 gs /Cs1 CS 0 0 1 SC /Gs2 gs 4 4 20 20 re B Q"),
            ("1 0 0 rg 0 0 1 RG 2 2 m 20 2 l 20 20 l b", "", "q Q q /Cs1 cs 1 0 0 sc /Cs1 CS 0 0 1 SC 2 2 m 20 2 l 20 20 l h B Q"),
            ("0 1 1 0 k 1 1 30 30 re f", "", "q Q q 0 1 1 0 k 1 1 30 30 re f Q"),
            // A path clip after a rectangle's is written before it.
            ("2 2 20 20 re W n 4 4 m 20 4 l 12 20 l h W n 1 0 0 rg 0 0 32 32 re f", "",
             "q Q q 4 4 m 20 4 l 12 20 l h W n 2 2 20 20 re W n /Cs1 cs 1 0 0 sc 0 0 32 32\nre f Q"),
            // Through a stroke's CTM and back: 0.1 is 0.0999999999999996.
            ("q 1 0 0 1 11.6 22.313 cm 0 0 1 RG 21.465 26 m 0.1 27.197 29 17.1 11.5 5.885 c S Q", "",
             "q Q q /Cs1 CS 0 0 1 SC q 1 0 0 1 11.6 22.313 cm 21.465 26 m 0.10 27.197 29\n17.1 11.5 5.885 c S Q Q"),
        ];
        for (content, resources, want) in cases {
            let got = content_of(&pdf(content, resources)).unwrap_or_else(|e| panic!("{content}: {e}"));
            assert_eq!(&got, want, "{content}");
        }
    }

    /// CoreGraphics's content streams for these pages, on macOS 27.2.
    #[test]
    fn numbers_and_states_are_coregraphics_s() {
        let resources = "/ExtGState << /A << /ca 0.5 >> /B << /ca 1 >> /S << /CA 0.25 >> /T << /SA true >> /U << /SA false >> /L << /LW 2 /LC 1 /LJ 2 /ML 4 >> >>";
        let cases: &[(&str, &str)] = &[
            // The quick and the exact reading, by what follows.
            ("31.000015 5 m 31.000015\t9 l 0.083282395 20.745425 l 1 0 l h f",
             "q Q q 31.00001 5 m 31.00002 9 l 0.08328239 20.74542 l 1 0 l h f Q"),
            // Fused products; a rectangle's size by itself.
            ("q 0.8 0.6 -0.6 0.8 5 1 cm 21.000005 15.59 m 13.607195 24.017185 l 12.3 3.14 l h f Q 37.036305 31 16.851895 37.555765 re f",
             "q Q q 12.446 26.072 m 1.475445 28.37806 l 12.956 10.892 l h f 37.0363 31 16.85189 37.55577\nre f Q"),
            // The first rectangle by its sides, later ones by their corners.
            ("q 1 0 0 1 1.2345 0.77 cm 20.745425 24 16.211 5.395 re 20.745425 24 16.211 5.395 re f Q",
             "q Q q 21.97992 24.77 m 38.19093 24.77 l 38.19093 30.165 l 21.97992 30.165\nl h 21.97992 24.77 m 38.19092 24.77 l 38.19092 30.165 l 21.97992 30.165 l\nh f Q"),
            // A mirrored one, filled, stroked and as a clip.
            ("q 1 0 0 -1 0.3 99 cm 4.1 5.2 20.33 11.7 re S 4.1 5.2 20.33 11.7 re W n 1 1 30 30 re f Q",
             "q Q q q 1 0 0 -1 0.3 99 cm 4.1 5.2 m 24.43 5.2 l 24.43 16.9 l 4.1 16.9 l h\nS Q Q q 4.4 93.8 m 24.73 93.8 l 24.73 82.1 l 4.4 82.1 l h W n 1.3 98 m 31.3\n98 l 31.3 68 l 1.3 68 l h f Q"),
            // A stroked rectangle, back by two corners.
            ("q 1.1 0 0 0.7 1 1 cm 12.345675 9.87 21.345675 11.000005 re S Q",
             "q Q q q 1.1 0 0 0.7 1 1 cm 12.34568 9.87 21.34567 11.00001 re S Q Q"),
            // Rectangles apart clip to nothing.
            ("1 1 4 4 re W n 9 9 4 4 re W n 0 0 32 32 re f",
             "q Q q 0 0 0 0 re W n 0 0 32 32 re f Q"),
            // A clip made again after a restore, though equal.
            ("q 2 2 20 20 re W n 1 1 9 9 re f Q q 2 2 20 20 re W n 1 1 9 9 re f Q",
             "q Q q 2 2 20 20 re W n 1 1 9 9 re f Q q 2 2 20 20 re W n 1 1 9 9 re f Q"),
            // V from the current point, solved.
            ("q 0.6 0 0 0.9 1 1 cm 1 1 m 36.698896 15.41275 l 3 3 4 4 v h f Q",
             "q Q q 1.6 1.9 m 23.01934 14.87148 l 23.01934 14.87147 2.8 3.7 3.4 4.6 c h\nf Q"),
            // Dashes.
            ("[3 1] 1 d 0 0 m 5 5 l S [] 3 d 0 0 m 5 5 l S",
             "q Q q [ 3 1 ] 1 d 0 0 m 5 5 l S [] 0 d 0 0 m 5 5 l S Q"),
            // Cs alone is opaque until a colour.
            ("/A gs /DeviceRGB cs 1 1 5 5 re f 1 0 0 sc 1 1 5 5 re f /S gs /DeviceGray CS 1 1 m 5 5 l S",
             "q Q q /Cs1 cs 0 0 0 sc 1 1 5 5 re f /Cs1 cs 1 0 0 sc /Gs1 gs 1 1 5 5 re f\n1 1 m 5 5 l S Q"),
            // Adjustment is said once a stroke has it.
            ("/T gs 1 1 5 5 re f 1 1 m 5 5 l S /U gs 1 1 5 5 re f 1 1 m 5 5 l S",
             "q Q q 1 1 5 5 re f /Gs1 gs 1 1 m 5 5 l S 1 1 5 5 re f /Gs2 gs 1 1 m 5 5 l\nS Q"),
            // And after a clip.
            ("q /T gs 1 1 m 5 5 l S 1 1 9 9 re W n 1 1 5 5 re f Q 1 1 5 5 re f",
             "q Q q /Gs1 gs 1 1 m 5 5 l S Q q 1 1 9 9 re W n /Gs1 gs 1 1 5 5 re f Q q 1 1 5 5\nre f Q"),
            // Line state of an ExtGState; intents; i is ignored.
            ("/L gs 0.5 i /Perceptual ri 1 1 m 5 5 l 9 1 l S /Other ri 1 1 5 5 re f",
             "q Q q 2 w 1 J 2 j 4 M /Perceptual ri 1 1 m 5 5 l 9 1 l S /RelativeColorimetric\nri 1 1 5 5 re f Q"),
            // A miter limit under 1 is ignored.
            ("4 M 0.5 M 1 1 m 9 9 l 17 1 l S", "q Q q 4 M 1 1 m 9 9 l 17 1 l S Q"),
            ("2 M 0 M 1 1 m 9 9 l S 1 M 1 1 m 9 9 l S", "q Q q 2 M 1 1 m 9 9 l S 1 M 1 1 m 9 9 l S Q"),
            // Colours are clamped.
            ("1.2 -0.1 0.5 rg 1 1 5 5 re f 0 0 0 1.5 k 1 1 5 5 re f",
             "q Q q /Cs1 cs 1 0 0.5 sc 1 1 5 5 re f 0 0 0 1 k 1 1 5 5 re f Q"),
            // The last of moves; a rectangle takes the place of one.
            ("3 3 m 1 1 m 5 5 l 9 1 l f 3 3 m 1 1 5 5 re f 1 1 m 6 1 l 6 6 l 1 6 l h 1 1 m f",
             "q Q q 1 1 m 5 5 l 9 1 l f 1 1 m 6 1 l 6 6 l 1 6 l h f 1 1 5 5 re f Q"),
        ];
        for (content, want) in cases {
            let got = content_of(&pdf(content, resources)).unwrap_or_else(|e| panic!("{content}: {e}"));
            assert_eq!(&got, want, "{content}");
        }
        // 300 lines are stroked 127 at a time.
        let lines: String = (1..300).map(|k| format!(" {} {} l", k % 30, k % 7)).collect();
        let got = content_of(&pdf(&format!("0 0 m{lines} S"), "")).unwrap();
        assert_eq!(got.split('S').map(|p| p.split_whitespace().filter(|t| *t == "l").count()).collect::<Vec<_>>(), [127, 127, 45, 0]);
        assert!(read(&pdf("1 1 0 0 3 3 cm 1 1 5 5 re f", "")).is_err());
    }

    /// The ID and the Info Xcode 27.2 keeps of files that end in these
    /// trailers.
    #[test]
    fn ids_and_dates_are_xcode_s() {
        const ID: &str = "/ID [ <00112233445566778899aabbccddeeff>\n<0123456789ABCDEF0123456789abcdef> ]";
        let with = |entries: &str, trailer: &str| {
            let file = pdf_with("1 1 9 9 re f", "", entries, trailer);
            let read = Pdf::new(file.clone()).unwrap();
            (file_id(&file, &read), info(&read))
        };
        let kept = ["00112233445566778899aabbccddeeff".to_string(), "0123456789abcdef0123456789abcdef".to_string()];
        let zeros = ["0".repeat(32), "0".repeat(32)];
        for (trailer, want) in [
            (format!("/Info << >> {ID}"), &kept),
            (format!("/Info 5 0 R {ID}"), &kept),
            (format!("{ID} /Info << /Producer (x) >>"), &kept),
            (ID.to_string(), &zeros),
            (format!("{ID} /Info 9 0 R"), &zeros),
            ("/Info << >> /ID [(some) (id)]".into(), &zeros),
            ("/Info << >>".into(), &zeros),
        ] {
            assert_eq!(with("", &trailer).0.as_ref(), Ok(want), "{trailer}");
        }
        for (entries, want) in [
            ("/Producer (a \\(b\\))", "/Producer (a \\(b\\))"),
            ("/ModDate (D:20200101000000Z)", ""),
            ("/CreationDate (D:20200101000000+02'00')", "/CreationDate (D:20191231220000Z00'00') /ModDate (D:20191231220000Z00'00')"),
            ("/CreationDate (D:20200101000000+02'00)", "/CreationDate (D:20200101000000Z00'00') /ModDate (D:20200101000000Z00'00')"),
        ] {
            assert_eq!(with(entries, "/Info 5 0 R").1.unwrap().join(" "), want, "{entries}");
        }
    }

    /// A profile without an ID is kept as it is; one with an ID of its own
    /// is refused.
    #[test]
    fn profiles_are_kept_or_refused() {
        let mut profile = vec![0; 132];
        profile[3] = 132;
        profile[16..20].copy_from_slice(b"RGB ");
        profile[36..40].copy_from_slice(b"acsp");
        let mut resources = Resources::default();
        assert_eq!(resources.profile(&profile, 3), Ok(2));
        assert_eq!(resources.profile(&profile, 3), Ok(2));
        assert_eq!(resources.profiles[0].data, profile);
        assert!(resources.profile(&profile, 1).is_err());
        profile[84] = 1;
        assert!(resources.profile(&profile, 3).is_err());
    }

    #[test]
    fn numbers_are_xcode_s() {
        for (x, want) in [
            (0.0000005, "0"), (0.000001929900001, "0.000001929900"), (0.0000015, "0.0000015"), (0.0999981986, "0.09999820"),
            (0.0999999999999996, "0.10"), (0.5000004118, "0.5"), (0.8999997235, "0.9"), (0.0100000635, "0.01"),
            (0.1318000099, "0.1318000"), (0.6939910042, "0.6939910"), (0.9999995, "1"), (6.2105602811, "6.21056"),
            (123456.789, "123456.8"), (12345678.0, "12345678"), (-1.5, "-1.5"), (-0.0000001, "0"), (29.987654, "29.98765"),
        ] {
            assert_eq!(number(x).unwrap(), want, "{x}");
        }
        for (x, want) in [
            (0.999999, "1.0"), (0.0999999, "0.10"), (0.9999995, "1"), (0.1f64.next_down(), "0.10"), (0.1, "0.1"), (0.1f64.next_up(), "0.1"),
            (24.000014999999998, "24.00001"), (1048576.5, "1048576"), (1048577.5, "1048578"), (0.00000999999999, "0.000010"), (1e-6, "0.000001"),
        ] {
            assert_eq!(number(x).unwrap(), want, "{x}");
        }
        assert!(number(1e8).is_err());
    }

    /// Whole files where no colour profile is needed: Xcode 27.2's, by
    /// length and CRC-32.
    #[test]
    fn files_are_xcode_s() {
        let no_profile = |_: usize| -> Result<Vec<u8>, String> { panic!("no profile is needed") };
        for (content, length, crc) in [("0 g 1 1 30 30 re f", 682, 0x23b6e06au32), ("0 1 1 0 k 1 1 30 30 re f", 689, 0xfe77bc9f)] {
            let file = read(&pdf(content, "")).unwrap().write(&[], &["0".repeat(32), "0".repeat(32)], &no_profile).unwrap();
            assert_eq!((file.len(), crate::image::crc32_of(&file)), (length, crc), "{content}");
        }
    }
}
