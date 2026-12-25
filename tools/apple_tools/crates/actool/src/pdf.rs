//! A vector set's PDF as Xcode stores it: not the file, but its page drawn
//! again into a new PDF by CoreGraphics (docs/clean-room/actool.md, "Exact
//! PDFs"). This replays a page of paths, fills, strokes, clips, colours,
//! line state, transforms and constant alpha, and writes what CoreGraphics
//! writes for them; anything else is an error, and the file is stored as it
//! is (relaxed).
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

use std::collections::HashMap;

use hayro::hayro_syntax::Pdf;

type Matrix = [f64; 6];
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

fn multiply(a: &Matrix, b: &Matrix) -> Matrix {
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
fn apply(m: &Matrix, (x, y): (f64, f64)) -> (f64, f64) {
    (m[0].mul_add(x, m[2] * y) + m[4], m[1].mul_add(x, m[3] * y) + m[5])
}

/// The order of the steps is the one of 21 tried whose last digits are
/// CoreGraphics's (158,800 coordinates half a last digit off).
fn invert(m: &Matrix) -> Matrix {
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
            clip_number: 0,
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

/// The colour spaces and states (alphas, overprint modes) the content names,
/// in order of use, and the profiles of the page's own spaces, from 2 on.
#[derive(Default)]
struct Resources {
    spaces: Vec<usize>,
    alphas: Vec<(&'static str, f64)>,
    profiles: Vec<Profile>,
}

/// An ICC profile of a page's.
struct Profile {
    components: usize,
    /// As CoreGraphics writes it.
    data: Vec<u8>,
    /// Whether a fill in it has the bytes of one in sRGB, for each
    /// component's `floor(v · 255 + 0.5)`.
    srgb: bool,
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
    /// `/CsN` for a space.
    fn space(&mut self, space: usize) -> String {
        let n = match self.spaces.iter().position(|&s| s == space) {
            Some(n) => n,
            None => {
                self.spaces.push(space);
                self.spaces.len() - 1
            }
        };
        format!("/Cs{}", n + 1)
    }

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
        self.profiles.push(Profile { components, data: written, srgb: sha == SRGB2014_SHA });
        Ok(self.profiles.len() + 1)
    }

    /// The state that sets `key`: one for all the values written alike.
    fn alpha(&mut self, key: &'static str, value: f64) -> String {
        let value = four_decimals(value);
        let n = match self.alphas.iter().position(|a| a.0 == key && a.1 == value) {
            Some(n) => n,
            None => {
                self.alphas.push((key, value));
                self.alphas.len() - 1
            }
        };
        format!("/Gs{}", n + 1)
    }
}

/// A fill of a page this actool can draw as CoreGraphics does
/// (crate::cgraster): its path in page space (the CTM applied), its rule
/// and its colour as sRGB bytes, `floor(v · (alpha · 255) + 0.5)`.
pub struct Fill {
    pub path: Vec<crate::cgraster::Element>,
    pub even_odd: bool,
    /// The path it's painted through.
    pub clip: Option<Through>,
    /// The path is stroked so, instead of filled.
    pub stroke: Option<Stroke>,
    /// Premultiplied.
    pub colour: [u8; 4],
    /// Painted with this instead of the colour, in pixels.
    pub gradient: Option<crate::gradient::Gradient>,
    /// Instead of the path: fills drawn apart, then over what is there with
    /// this opacity.
    pub layer: Option<(Vec<Fill>, u8)>,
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
}

/// How a path is stroked.
pub struct Stroke {
    /// In page space.
    pub width: f64,
    pub style: crate::cgstroke::Style,
    /// Whether the CTM mirrors, which the outline is made before.
    pub mirrored: bool,
    /// Whether there is no CTM, so that the path's numbers are its own.
    pub plain: bool,
}

/// The content CoreGraphics writes, as tokens.
struct Writer {
    /// The page's paintings while they are all of a kind this actool draws
    /// (`record`); None once one isn't.
    fills: Option<Vec<Fill>>,
    /// The rectangle last painted through, after those around it
    /// (`clipped_twice`).
    through: Vec<[f64; 4]>,
    /// The page's size.
    size: (f64, f64),
    out: Vec<String>,
    /// What the written content has set, inside its `q`.
    written: State,
    open: bool,
    /// Whether anything is painted since the last `q`.
    painted: bool,
    /// The first number that can't be written as CoreGraphics would.
    error: Option<String>,
    resources: Resources,
}

impl Writer {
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
        match colour {
            Colour::Gray(_) | Colour::Rgb(_) | Colour::Icc(..) => {
                let (space, values) = match colour {
                    Colour::Gray(g) => (GRAY, vec![g]),
                    Colour::Icc(space, n, c) => (space, c[..n].to_vec()),
                    Colour::Rgb(c) => (SRGB, c.to_vec()),
                    Colour::Cmyk(_) => unreachable!(),
                };
                // The space is written again after a colour in a Device
                // space, not after one in this space by its profile (72
                // pairs of colours).
                if !matches!(before, Colour::Icc(s, ..) if s == space) {
                    let name = self.resources.space(space);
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
        }
        let written = if stroke { self.written.stroke.1 } else { self.written.fill.1 };
        if alpha != written {
            let name = self.resources.alpha(a, alpha);
            self.push(name);
            self.push("gs");
        }
        if stroke {
            self.written.stroke = (colour, alpha);
        } else {
            self.written.fill = (colour, alpha);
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
    fn clip(&mut self, clip: &[Clip], number: usize) {
        if self.written.clip_number == number {
            return;
        }
        // (`written.clip` holds the written clips, rectangle included.)
        let from = if clip.starts_with(&self.written.clip) && !self.painted {
            self.written.clip.len()
        } else {
            self.push("Q");
            self.push("q");
            self.written = State::initial();
            self.painted = false;
            0
        };
        for c in &clip[from..] {
            self.path(&c.path);
            self.push(if c.even_odd { "W*" } else { "W" });
            self.push("n");
        }
        self.written.clip = clip.to_vec();
        self.written.clip_number = number;
    }

    /// Keeps a painting for drawing, while every one is an opaque fill of a
    /// grey or RGB colour without a clip inside the page.
    fn record(&mut self, state: &State, path: &[Segment], op: &str) {
        let Some(mut fills) = self.fills.take() else { return };
        // A clip to the whole page changes nothing, unless the page ends inside
        // a pixel. (Its size comes in float32.)
        let (w, h) = self.size;
        let pixels = |v: f64| (v - v.round()).abs() < 1e-4;
        let whole = |[x, y, across, up]: [f64; 4]| x <= 0.0 && y <= 0.0 && x + across >= w - 1e-4 && y + up >= h - 1e-4 && (pixels(w) || x + across > w.ceil()) && (pixels(h) || y + up > h.ceil());
        // One clip at most.
        let clip = match (state.clip.as_slice(), state.clip_rect.filter(|r| !whole(*r))) {
            ([], None) => None,
            ([], Some([x, y, w, h])) => Some(Through { path: elements(&[Segment::Rect(x, y, w, h)]), even_odd: false, rect: true }),
            ([c], None) => Some(Through { path: elements(&c.path), even_odd: c.even_odd, rect: false }),
            _ => return,
        };
        if self.clipped_twice(state) {
            return;
        }
        let outline = elements(&transformed(path, &state.ctm));
        if matches!(op, "f" | "f*" | "B" | "B*") {
            let Some(colour) = self.bytes(state.fill, state.intent) else { return };
            fills.push(Fill { path: outline.clone(), even_odd: op.ends_with('*'), clip: clip.clone(), stroke: None, colour, gradient: None, layer: None });
        }
        if matches!(op, "S" | "B" | "B*") {
            let Some(colour) = self.bytes(state.stroke, state.intent) else { return };
            // (Only a similarity keeps one width all round.)
            let [a, b, c, d, ..] = state.ctm;
            let similar = (a * a + b * b - c * c - d * d).abs() <= 1e-12 && (a * c + b * d).abs() <= 1e-12;
            let both = op != "S" && (state.fill.1 != 1.0 || state.stroke.1 != 1.0);
            if !similar || both || state.adjusted || !state.dash.0.is_empty() || pieces(path).len() > 1 {
                return;
            }
            use crate::cgstroke::{Cap, Join, Style};
            let style = Style { join: [Join::Miter, Join::Round, Join::Bevel][state.join as usize], cap: [Cap::Butt, Cap::Round, Cap::Square][state.cap as usize], miter_limit: state.miter };
            let stroke = Stroke { width: state.width * a.hypot(b), style, mirrored: a * d - b * c < 0.0, plain: state.ctm == IDENTITY };
            fills.push(Fill { path: outline, even_odd: false, clip, stroke: Some(stroke), colour, gradient: None, layer: None });
        }
        self.fills = Some(fills);
    }

    /// Whether the edge of an earlier clip counts too: painting through a
    /// rectangle after a larger one around it, CoreGraphics multiplies the
    /// two's coverage, though the first was restored away, which shows where it
    /// ends inside a pixel the later one has too. After a painting without a
    /// clip, or through a rectangle not within the first, it doesn't (4,000
    /// pairs of ours, of rectangles and paths).
    fn clipped_twice(&mut self, state: &State) -> bool {
        let Some(now) = state.clip_rect else {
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
        while self.through.last().is_some_and(|last| !within(sides(now), sides(*last))) {
            self.through.pop();
        }
        if self.through.last() != Some(&now) {
            self.through.push(now);
        }
        let inside = |v: f64| (v - v.round()).abs() > 1e-4;
        let doubt = state.clip_doubt && sides(now).into_iter().any(inside);
        let around = &self.through[..self.through.len() - 1];
        doubt || around.iter().any(|r| sides(*r).into_iter().zip(sides(now)).any(|(first, now)| inside(first) && (first - now).abs() < 1.0))
    }

    /// A colour's premultiplied sRGB bytes, where they're known: in single
    /// precision, of 3,000 RGB products near a half and 2,300 opaque ones none
    /// is wrong. Greys go another way there, some a level down, so those are
    /// left out, but for opaque tenths (`0.5 g`), which are right.
    fn bytes(&self, (colour, alpha): (Colour, f64), intent: &str) -> Option<[u8; 4]> {
        let scaled = |v: f64| f64::from(v.clamp(0.0, 1.0) as f32 * (alpha as f32 * 255.0));
        let byte = |v: f64| (scaled(v) + 0.5).floor() as u8;
        let clear = |v: f64| (scaled(v).fract() - 0.5).abs() > 1e-4 || alpha == 1.0 && (v * 10.0 - (v * 10.0).round()).abs() < 1e-9;
        let [r, g, b] = match colour {
            Colour::Rgb(c) | Colour::Icc(SRGB, _, c) => c.map(byte),
            Colour::Gray(g) | Colour::Icc(GRAY, _, [g, ..]) if clear(g) => [byte(g); 3],
            // (Under the absolute intent another white point shifts it.)
            Colour::Icc(i, _, c) if i > SRGB.max(GRAY) && self.resources.profiles[i - 2].srgb && intent == INTENTS[0] && c.into_iter().all(clear) => c.map(byte),
            // (Xcode stores two bitmaps of a page in Display P3, one of them
            // in 16 bits: one of the app survey's.)
            Colour::Gray(_) | Colour::Icc(..) | Colour::Cmyk(_) => return None,
        };
        Some([r, g, b, byte(1.0)])
    }

    fn paint(&mut self, state: &State, path: &[Segment], op: &str) {
        if path.is_empty() {
            return;
        }
        if !self.open {
            self.push("q");
            self.open = true;
        }
        self.clip(&state.clips(), state.clip_number);
        self.record(state, path, op);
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
            let name = self.resources.alpha("SA", state.adjusted as u8 as f64);
            self.push(name);
            self.push("gs");
            self.written.adjusted = state.adjusted;
        }
        if state.intent != self.written.intent {
            self.push(format!("/{}", state.intent));
            self.push("ri");
            self.written.intent = state.intent;
        }
        if fills && state.fill != self.written.fill {
            self.colour(state.fill, false);
        }
        if strokes && state.stroke != self.written.stroke {
            self.colour(state.stroke, true);
        }
        if state.overprint_mode != self.written.overprint_mode {
            let name = self.resources.alpha("OPM", state.overprint_mode as f64);
            self.push(name);
            self.push("gs");
            self.written.overprint_mode = state.overprint_mode;
        }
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
        self.painted = true;
    }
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
    let name = if space == GRAY { "generic_gray_gamma_2_2.icc" } else { "srgb.icc" };
    let path = std::path::Path::new(&developer).join("Toolchains/XcodeDefault.xctoolchain/usr/share/colorsync").join(name);
    std::fs::read(&path).map_err(|e| format!("{}: {e} (an SDK archive packaged before it kept the Mac's colour profiles)", path.display()))
}

/// The PDF Xcode stores for a vector set's `data`.
pub fn rewrite(data: &[u8]) -> Result<Vec<u8>, String> {
    let (content, resources, size, _) = draw(data)?;
    let pdf = Pdf::new(data.to_vec()).map_err(|e| format!("not a PDF Xcode could read ({e:?})"))?;
    assemble(&content, &resources, size, &info(&pdf)?, &file_id(data, &pdf)?, &profile)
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

/// The page of `data` as fills this actool draws as CoreGraphics does, when
/// that's all it holds, and its height; None otherwise.
pub fn fills(data: &[u8]) -> Option<(Vec<Fill>, f64)> {
    draw(data).ok().and_then(|(_, _, (_, height), fills)| fills.map(|f| (f, height)))
}

/// The page of `data` drawn again: the content stream, the resources it
/// names, the page's size and its fills (`Writer::fills`).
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

fn draw(data: &[u8]) -> Result<(String, Resources, (f64, f64), Option<Vec<Fill>>), String> {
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

    let mut w = Writer { fills: Some(Vec::new()), through: Vec::new(), size, out: vec!["q".into(), "Q".into()], written: State::initial(), open: false, painted: false, error: None, resources: Resources::default() };
    // What the page has the Device spaces stand for.
    let mut default = |name: &[u8], components: usize| -> Result<Option<usize>, String> {
        let Some(space) = resources.get_color_space(&hayro::hayro_syntax::object::Name::new_unescaped(name)) else { return Ok(None) };
        match own_space(space) {
            Some((profile, n)) if n == components => w.resources.profile(&profile, n).map(Some),
            _ => fail("a PDF with a default colour space of this kind is not supported by this actool"),
        }
    };
    let (default_gray, default_rgb) = (default(b"DefaultGray", 1)?, default(b"DefaultRGB", 3)?);
    if resources.get_color_space(&hayro::hayro_syntax::object::Name::new_unescaped(b"DefaultCMYK")).is_some() {
        return fail("a PDF with a default colour space of this kind is not supported by this actool");
    }
    let mut state = State::initial();
    let mut stack: Vec<State> = Vec::new();
    let mut path: Vec<Segment> = Vec::new();
    let mut current = (0.0, 0.0);
    let mut start = (0.0, 0.0);
    let mut pending_clip: Option<bool> = None;
    let mut clips = 0;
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
            "M" => {
                want(1)?;
                state.miter = nums[0];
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
                    other => {
                        let n = hayro::hayro_syntax::object::Name::new_unescaped(other.as_bytes());
                        match resources.get_color_space(&n).and_then(own_space) {
                            Some((profile, components)) => Colour::Icc(w.resources.profile(&profile, components)?, components, [0.0; 3]),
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
                let colour = match (current, nums.len()) {
                    (Colour::Gray(_), 1) => Colour::Gray(unit(nums[0])),
                    (Colour::Rgb(_), 3) => Colour::Rgb([nums[0], nums[1], nums[2]].map(unit)),
                    (Colour::Cmyk(_), 4) => Colour::Cmyk([nums[0], nums[1], nums[2], nums[3]].map(unit)),
                    (Colour::Icc(space, 1, _), 1) => Colour::Icc(space, 1, [unit(nums[0]), 0.0, 0.0]),
                    (Colour::Icc(space, 3, _), 3) => Colour::Icc(space, 3, [nums[0], nums[1], nums[2]].map(unit)),
                    _ => return fail(format!("{op} with these operands is not supported by this actool")),
                };
                if operands.len() != nums.len() {
                    return fail(format!("{op} with a pattern is not supported by this actool"));
                }
                set_colour(&mut state, stroke, colour);
            }
            "gs" => {
                let [Token::Name(name)] = operands.as_slice() else {
                    return fail("gs with these operands is not supported by this actool");
                };
                let n = hayro::hayro_syntax::object::Name::new_unescaped(name.as_bytes());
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
                        "ML" => state.miter = short(dict.get(b"ML"))?,
                        "OPM" => state.overprint_mode = dict.get::<i64>(b"OPM").filter(|m| (0..=1).contains(m)).ok_or("an ExtGState's OPM isn't 0 or 1")?,
                        // What CoreGraphics leaves out (27 probes).
                        "AIS" | "TK" => {}
                        "SA" => state.adjust = dict.get::<bool>(b"SA").ok_or("an ExtGState's SA isn't true or false")?,
                        "BM" if dict.get::<hayro::hayro_syntax::object::Name>(b"BM").is_some_and(|n| [&b"Normal"[..], b"Compatible"].contains(&n.as_ref())) => {}
                        "SMask" if dict.get::<hayro::hayro_syntax::object::Name>(b"SMask").is_some_and(|n| n.as_ref() == b"None") => {}
                        "OP" if dict.get::<bool>(b"OP") == Some(false) => {}
                        "op" if dict.get::<bool>(b"op") == Some(false) => {}
                        other => return fail(format!("ExtGState key {other} in a PDF is not supported by this actool")),
                    }
                }
            }
            // Marks aren't written again (seven probes); a hidden layer's
            // content isn't either. `BX` and `EX` say what to do with operators
            // that aren't known, and none here is unknown.
            "BMC" | "BDC" => {
                if matches!(operands.first(), Some(Token::Name(n)) if n == "OC") && hides_layers(&pdf) {
                    return fail("a PDF with hidden layers is not supported by this actool");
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
                    "F" => "f",
                    "s" => "S",
                    "b" => "B",
                    "b*" => "B*",
                    other => other,
                };
                if paint != "n" {
                    if matches!(paint, "S" | "B" | "B*") && !path.is_empty() {
                        state.adjusted = state.adjust;
                    }
                    w.paint(&state, &path, paint);
                }
                if let Some(even_odd) = pending_clip.take() {
                    clips += 1;
                    add_clip(&mut state, &path, even_odd, clips)?;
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
    if w.open {
        w.push("Q");
    }
    if let Some(e) = w.error.take() {
        return Err(e);
    }

    let mut content = String::new();
    let mut column = 0;
    for (i, t) in w.out.iter().enumerate() {
        if i > 0 {
            if column >= 73 {
                content.push('\n');
                column = 0;
            } else {
                content.push(' ');
                column += 1;
            }
        }
        content.push_str(t);
        column += t.len();
    }
    Ok((content, w.resources, size, w.fills))
}

/// The file CoreGraphics writes for a content stream, with `profile`'s ICC
/// profiles.
fn assemble(content: &str, res: &Resources, (width, height): (f64, f64), info: &[String], id: &[String; 2], profile: &dyn Fn(usize) -> Result<Vec<u8>, String>) -> Result<Vec<u8>, String> {
    let spaces = res.spaces.len();
    let alphas = res.alphas.len();
    let space_object = |i: usize| 5 + i;
    let alpha_object = |i: usize| 5 + spaces + i;
    let profile_object = |i: usize| 5 + spaces + alphas + i;
    let catalog = 5 + 2 * spaces + alphas;

    let mut file = b"%PDF-1.3\n%\xc4\xe5\xf2\xe5\xeb\xa7\xf3\xa0\xd0\xc4\xc6\n".to_vec();
    let mut offsets: HashMap<usize, usize> = HashMap::new();
    let mut object = |file: &mut Vec<u8>, n: usize, body: &[u8]| {
        offsets.insert(n, file.len());
        file.extend_from_slice(format!("{n} 0 obj\n").as_bytes());
        file.extend_from_slice(body);
        file.extend_from_slice(b"\nendobj\n");
    };
    let stream = |dict: &str, data: &[u8]| -> Vec<u8> {
        let deflated = crate::image::zlib_level_1(data);
        let mut s = wrap(&format!("<< {dict}/Length {} /Filter /FlateDecode >>", deflated.len())).into_bytes();
        s.extend_from_slice(b"\nstream\n");
        s.extend_from_slice(&deflated);
        s.extend_from_slice(b"\nendstream");
        s
    };
    object(&mut file, 4, &stream("", content.as_bytes()));
    object(&mut file, 1, b"<< /Type /Page /Parent 2 0 R /Resources 3 0 R /Contents 4 0 R >>");
    let mut dict = "<< /ProcSet [ /PDF ] ".to_string();
    if spaces > 0 {
        dict.push_str("/ColorSpace << ");
        for i in 0..spaces {
            dict.push_str(&format!("/Cs{} {} 0 R ", i + 1, space_object(i)));
        }
        dict.push_str(">> ");
    }
    if alphas > 0 {
        dict.push_str("/ExtGState << ");
        for i in 0..alphas {
            dict.push_str(&format!("/Gs{} {} 0 R ", i + 1, alpha_object(i)));
        }
        dict.push_str(">> ");
    }
    dict.push_str(">>");
    object(&mut file, 3, wrap(&dict).as_bytes());
    for (i, (key, value)) in res.alphas.iter().enumerate() {
        let value = if *key == "SA" { (*value == 1.0).to_string() } else { number(*value)? };
        object(&mut file, alpha_object(i), wrap(&format!("<< /Type /ExtGState /{key} {value} >>")).as_bytes());
    }
    for (i, &space) in res.spaces.iter().enumerate() {
        let own = space.checked_sub(2).map(|i| &res.profiles[i]);
        let icc = own.map_or_else(|| profile(space), |p| Ok(p.data.clone()))?;
        let dict = if own.map_or(space == GRAY, |p| p.components == 1) { "/N 1 /Alternate /DeviceGray " } else { "/N 3 /Alternate /DeviceRGB " };
        object(&mut file, profile_object(i), &stream(dict, &icc));
        object(&mut file, space_object(i), format!("[ /ICCBased {} 0 R ]", profile_object(i)).as_bytes());
    }
    let pages = format!("<< /Type /Pages /MediaBox [0 0 {} {}] /Count 1 /Kids [ 1 0 R ] >>", number(width)?, number(height)?);
    object(&mut file, 2, wrap(&pages).as_bytes());
    object(&mut file, catalog, b"<< /Type /Catalog /Pages 2 0 R >>");
    let mut entries = vec!["<<".to_string()];
    entries.extend_from_slice(info);
    entries.push(">>".into());
    object(&mut file, catalog + 1, lines(&entries).as_bytes());
    let size = catalog + 2;
    let xref = file.len();
    file.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
    for n in 1..size {
        file.extend_from_slice(format!("{:010} 00000 n \n", offsets[&n]).as_bytes());
    }
    let trailer = format!("<< /Size {size} /Root {catalog} 0 R /Info {} 0 R /ID [ <{}> <{}> ] >>", catalog + 1, id[0], id[1]);
    file.extend_from_slice(format!("trailer\n{}\nstartxref\n{xref}\n%%EOF\n", wrap(&trailer)).as_bytes());
    Ok(file)
}

/// `text`'s tokens, a newline after one that ends a line of 73 characters.
fn wrap(text: &str) -> String {
    lines(&text.split(' ').collect::<Vec<_>>())
}

/// `tokens` as `wrap` joins them.
fn lines<T: AsRef<str>>(tokens: &[T]) -> String {
    let mut out = String::new();
    let mut column = 0;
    for (i, t) in tokens.iter().map(AsRef::as_ref).enumerate() {
        if i > 0 {
            if column >= 73 {
                out.push('\n');
                column = 0;
            } else {
                out.push(' ');
                column += 1;
            }
        }
        out.push_str(t);
        column += t.len();
    }
    out
}

/// A colour's component as CoreGraphics takes it.
fn unit(v: f64) -> f64 {
    v.clamp(0.0, 1.0)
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
    let path = clipped(path, &state.ctm);
    if let [Segment::Rect(x, y, w, h)] = path.as_slice() {
        let (x0, y0, x1, y1) = match state.clip_rect {
            Some([a, b, c, d]) => (a.max(*x), b.max(*y), (a + c).min(x + w), (b + d).min(y + h)),
            None => (*x, *y, x + w, y + h),
        };
        // Rectangles apart leave an empty one at the origin (4 probes).
        if x1 < x0 || y1 < y0 {
            state.clip_rect = Some([0.0; 4]);
            state.clip_number = number;
            return Ok(());
        }
        if x1 == x0 || y1 == y0 || state.clip_rect == Some([0.0; 4]) {
            return fail("an empty clip in a PDF is not supported by this actool");
        }
        state.clip_doubt |= state.clip_rect.is_some_and(|r| {
            let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
            r != [*x, *y, *w, *h] && near(r[0], x0) && near(r[1], y0) && near(r[0] + r[2], x1) && near(r[1] + r[3], y1) && (near(x + w, x1) || near(y + h, y1) || near(*x, x0) || near(*y, y0))
        });
        let all = match state.clip_rect {
            Some([a, b, c, d]) => (x0, y0, x1, y1) == (a, b, a + c, b + d),
            None => false,
        };
        if !all {
            state.clip_rect = Some([x0, y0, x1 - x0, y1 - y0]);
            state.clip_number = number;
        }
        return Ok(());
    }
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

    /// With an Info dictionary's entries and more in its trailer.
    fn pdf_with(content: &str, resources: &str, info: &str, trailer: &str) -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 32 32] /Contents 4 0 R /Resources << {resources} >> >>"),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
            format!("<< {info} >>"),
        ];
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, o) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
        }
        let xref = out.len();
        out.extend_from_slice(format!("xref\n0 6\n0000000000 65535 f \n").as_bytes());
        for o in offsets {
            out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(format!("trailer\n<< /Size 6 /Root 1 0 R {trailer} >>\nstartxref\n{xref}\n%%EOF\n").as_bytes());
        out
    }

    const ALPHA: &str = "/ExtGState << /A << /ca 0.5 >> /B << /ca 1 >> /S << /CA 0.25 >> /D << /CA 0.25 /ca 0.75 >> >>";

    /// Colours under an alpha near a half, as CoreGraphics draws them.
    #[test]
    fn colours_are_in_single_precision() {
        for (red, alpha, byte) in [(0.5588235, 0.2, 29), (0.2124183, 0.6, 33), (0.2990196, 0.4, 31), (0.1495098, 0.8, 31)] {
            let page = pdf(&format!("/A gs {red} 0 1 rg 0 0 4 4 re f"), &format!("/ExtGState << /A << /ca {alpha} >> >>"));
            assert_eq!(fills(&page).unwrap().0[0].colour[0], byte);
        }
        assert!(fills(&pdf("0.5 g 0 0 4 4 re f", "")).is_some());
        assert!(fills(&pdf("0.0450980 g 0 0 4 4 re f", "")).is_none());
    }

    /// A rectangle clipped to after one around it isn't drawn where that one's
    /// side shows in it, and is after a painting without a clip or through a
    /// rectangle beside it.
    #[test]
    fn clips_one_after_another() {
        let drawn = |content: &str| fills(&pdf(content, "")).is_some();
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
        let (_, resources, _, _) = draw(&pdf("/A gs 1 1 5 5 re f /B gs 2 2 5 5 re f", two)).unwrap();
        assert_eq!(resources.alphas, [("ca", 0.5432)]);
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
            let (got, _, _, _) = draw(&pdf(content, resources)).unwrap_or_else(|e| panic!("{content}: {e}"));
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
            // Colours are clamped.
            ("1.2 -0.1 0.5 rg 1 1 5 5 re f 0 0 0 1.5 k 1 1 5 5 re f",
             "q Q q /Cs1 cs 1 0 0.5 sc 1 1 5 5 re f 0 0 0 1 k 1 1 5 5 re f Q"),
            // The last of moves; a rectangle takes the place of one.
            ("3 3 m 1 1 m 5 5 l 9 1 l f 3 3 m 1 1 5 5 re f 1 1 m 6 1 l 6 6 l 1 6 l h 1 1 m f",
             "q Q q 1 1 m 5 5 l 9 1 l f 1 1 m 6 1 l 6 6 l 1 6 l h f 1 1 5 5 re f Q"),
        ];
        for (content, want) in cases {
            let (got, _, _, _) = draw(&pdf(content, resources)).unwrap_or_else(|e| panic!("{content}: {e}"));
            assert_eq!(&got, want, "{content}");
        }
        // 300 lines are stroked 127 at a time.
        let lines: String = (1..300).map(|k| format!(" {} {} l", k % 30, k % 7)).collect();
        let (got, _, _, _) = draw(&pdf(&format!("0 0 m{lines} S"), "")).unwrap();
        assert_eq!(got.split('S').map(|p| p.split_whitespace().filter(|t| *t == "l").count()).collect::<Vec<_>>(), [127, 127, 45, 0]);
        assert!(draw(&pdf("1 1 0 0 3 3 cm 1 1 5 5 re f", "")).is_err());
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
            let (c, res, size, _) = draw(&pdf(content, "")).unwrap();
            let file = assemble(&c, &res, size, &[], &["0".repeat(32), "0".repeat(32)], &no_profile).unwrap();
            assert_eq!((file.len(), crate::image::crc32_of(&file)), (length, crc), "{content}");
        }
    }
}
