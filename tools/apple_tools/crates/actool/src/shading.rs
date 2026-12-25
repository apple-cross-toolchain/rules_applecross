//! The gradients of PDFs: axial and radial shadings and their functions, as
//! CoreGraphics writes them again and draws them (docs/clean-room/actool.md,
//! "Gradients in PDFs"), found from our own pages through its public API.

use hayro::hayro_syntax::object::{Dict, Object, Stream};

use crate::gradient::{Axis, Gradient};
use crate::pdf::{apply, invert, multiply, number, numbers_of, Matrix};

type Result<T> = std::result::Result<T, String>;

fn fail<T>(what: &str) -> Result<T> {
    Err(format!("{what} in a PDF is not supported by this actool"))
}

/// A gradient's colours along its axis.
#[derive(Clone, Debug, PartialEq)]
pub enum Function {
    /// A PostScript calculator, and its range.
    Calculator(Vec<Op>, Vec<f64>),
    /// A table of bytes, with its range and decoding.
    Sampled { size: usize, range: Vec<f64>, encode: [f64; 2], decode: Vec<f64>, samples: Vec<u8> },
    Exponential { from: Vec<f64>, to: Vec<f64>, power: f64, range: Option<Vec<f64>> },
    /// Functions each over a part of the axis: where one ends, and what its
    /// ends are to it.
    Stitched { parts: Vec<Function>, bounds: Vec<f64>, encode: Vec<f64>, range: Option<Vec<f64>> },
    /// One for each component.
    Each(Vec<Function>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Number(f64, String),
    Do(&'static str),
    Block(Vec<Op>),
}

/// The operators CoreGraphics' output is known of.
const OPERATORS: [&str; 28] = [
    "abs", "add", "and", "ceiling", "copy", "cvi", "cvr", "div", "dup", "eq", "exch", "false", "floor", "ge", "gt", "if", "ifelse", "index", "le", "lt", "mul", "ne", "neg", "not", "or", "pop", "sub", "true",
];

/// Reads a calculator's program. Its numbers are written with six decimals at
/// most.
fn program(text: &[u8]) -> Result<Vec<Op>> {
    let odd = "a gradient's program of this kind";
    let mut tokens: Vec<String> = Vec::new();
    let mut comment = false;
    let mut fresh = true;
    for &b in text {
        match b {
            b'\r' | b'\n' => (comment, fresh) = (false, true),
            _ if comment => {}
            b'%' => comment = true,
            b' ' | b'\t' | 0 | 12 => fresh = true,
            b'{' | b'}' => {
                tokens.push((b as char).into());
                fresh = true;
            }
            _ if b.is_ascii_graphic() => {
                if std::mem::take(&mut fresh) {
                    tokens.push(String::new());
                }
                tokens.last_mut().expect("a token was begun").push(b as char);
            }
            _ => return fail(odd),
        }
    }
    let mut open: Vec<Vec<Op>> = Vec::new();
    for (i, t) in tokens.iter().enumerate() {
        match t.as_str() {
            "{" => open.push(Vec::new()),
            "}" => {
                let block = open.pop().ok_or("a gradient's program closes more than it opens")?;
                match open.last_mut() {
                    Some(outer) => outer.push(Op::Block(block)),
                    None if i + 1 == tokens.len() => return Ok(block),
                    None => return fail(odd),
                }
            }
            t => {
                let op = match OPERATORS.iter().find(|o| **o == t) {
                    Some(o) => Op::Do(o),
                    None => {
                        if !t.bytes().all(|b| b.is_ascii_digit() || b == b'.' || b == b'-') || t.rfind('-').is_some_and(|i| i > 0) {
                            return fail(odd);
                        }
                        let v: f64 = t.parse().map_err(|_| "a gradient's program has a number that isn't one")?;
                        numeral(v)?
                    }
                };
                open.last_mut().ok_or("a gradient's program without braces")?.push(op);
            }
        }
    }
    fail(odd)
}

/// A number and how it's written: as others are from 1 on, under it with six
/// decimals at most, and next to a whole number as that (70 probes, ties among
/// them).
fn numeral(v: f64) -> Result<Op> {
    let a = v.abs();
    let s = if a >= 1.0 || a < 1e-6 || 1.0 - a < 1e-6 {
        crate::pdf::number(v)?
    } else {
        format!("{v:.6}").trim_end_matches('0').into()
    };
    Ok(Op::Number(v, s))
}

/// `ops` as CoreGraphics writes them, which simplifies a program as it reads
/// it: what puts something there and takes it away again goes, and sums of
/// numbers are done (100 probes; what isn't known of is refused).
fn simplified(ops: &[Op]) -> Result<Vec<Op>> {
    let mut out: Vec<Op> = Vec::new();
    for op in ops {
        match op {
            Op::Do(name) => simplify(&mut out, name)?,
            Op::Block(b) => out.push(Op::Block(simplified(b)?)),
            number => out.push(number.clone()),
        }
    }
    Ok(out)
}

/// `out` with `name` after it.
fn simplify(out: &mut Vec<Op>, name: &'static str) -> Result<()> {
    let odd = "a gradient's program of this kind";
    let value = |op: Option<&Op>| match op {
        Some(Op::Number(v, _)) => Some(*v),
        _ => None,
    };
    let is = |op: Option<&Op>, name: &str| matches!(op, Some(Op::Do(n)) if *n == name);
    let n = out.len();
    let (last, before) = (value(out.last()), if n > 1 { value(out.get(n - 2)) } else { None });
    let truth = |op: Option<&Op>| is(op, "true") || is(op, "false");
    let tail = if matches!(out.last(), Some(Op::Block(_))) { out.iter().rev().find(|o| !matches!(o, Op::Block(_))) } else { out.last() };
    if truth(tail) && name != "ifelse" {
        return fail(odd);
    }
    match name {
        "pop" if last.is_some() || is(out.last(), "dup") => {
            out.pop();
        }
        "pop" if is(out.last(), "exch") && before.is_some() => {
            out.pop();
            let number = out.pop().expect("a number");
            simplify(out, "pop")?;
            out.push(number);
        }
        "pop" if is(out.last(), "copy") && before == Some(2.0) => {
            out.truncate(n - 2);
            out.push(numeral(1.0)?);
            out.push(Op::Do("index"));
        }
        "pop" if is(out.last(), "copy") || is(out.last(), "index") => return fail(odd),
        "exch" if is(out.last(), "exch") => {
            out.pop();
        }
        "exch" if last.is_some() && before.is_some() => out.swap(n - 1, n - 2),
        "dup" if last.is_some() => out.push(out[n - 1].clone()),
        "copy" if last == Some(1.0) => {
            out.pop();
            simplify(out, "dup")?;
        }
        "copy" | "index" if last.is_none() || last == Some(0.0) || before.is_some() => return fail(odd),
        "add" | "sub" | "mul" | "gt" | "ge" | "lt" | "le" | "eq" | "ne" if last.is_some() && before.is_some() => {
            let mut stack = vec![before.unwrap_or_default(), last.unwrap_or_default()];
            run(&[Op::Do(name)], &mut stack).ok_or(odd)?;
            out.truncate(n - 2);
            out.push(match name {
                "add" | "sub" | "mul" => numeral(stack[0])?,
                _ => Op::Do(if stack[0] != 0.0 { "true" } else { "false" }),
            });
        }
        "add" | "sub" if last == Some(0.0) => {
            out.pop();
        }
        "mul" if last == Some(1.0) => {
            out.pop();
        }
        "mul" if last == Some(0.0) => {
            let zero = out.pop().expect("a number");
            simplify(out, "pop")?;
            out.push(zero);
        }
        "cvr" if last.is_some() => {}
        _ => out.push(Op::Do(name)),
    }
    Ok(())
}

/// Runs a program; None where it asks for what isn't there.
fn run(ops: &[Op], stack: &mut Vec<f64>) -> Option<()> {
    let mut blocks: Vec<&[Op]> = Vec::new();
    for op in ops {
        let name = match op {
            Op::Number(v, _) => {
                stack.push(*v);
                continue;
            }
            Op::Block(b) => {
                blocks.push(b);
                continue;
            }
            Op::Do(name) => *name,
        };
        let truth = |v: bool| v as u8 as f64;
        match name {
            "true" | "false" => stack.push(truth(name == "true")),
            "pop" => {
                stack.pop()?;
            }
            "dup" => stack.push(*stack.last()?),
            "exch" => {
                let n = stack.len();
                stack.swap(n.checked_sub(1)?, n.checked_sub(2)?);
            }
            "copy" | "index" => {
                let n = stack.pop().filter(|n| *n >= 0.0 && n.fract() == 0.0)? as usize;
                let from = stack.len().checked_sub(if name == "copy" { n } else { n + 1 })?;
                if name == "copy" {
                    stack.extend_from_within(from..);
                } else {
                    stack.push(stack[from]);
                }
            }
            "if" => {
                let then = blocks.pop()?;
                if stack.pop()? != 0.0 {
                    run(then, stack)?;
                }
            }
            "ifelse" => {
                let (other, then) = (blocks.pop()?, blocks.pop()?);
                run(if stack.pop()? != 0.0 { then } else { other }, stack)?;
            }
            "abs" | "neg" | "ceiling" | "floor" | "cvr" | "cvi" | "not" => {
                let v = stack.pop()?;
                stack.push(match name {
                    "abs" => v.abs(),
                    "neg" => -v,
                    "ceiling" => v.ceil(),
                    "floor" => v.floor(),
                    "cvi" => v.trunc(),
                    "not" => truth(v == 0.0),
                    _ => v,
                });
            }
            _ => {
                let (b, a) = (stack.pop()?, stack.pop()?);
                stack.push(match name {
                    "add" => a + b,
                    "sub" => a - b,
                    "mul" => a * b,
                    "div" => a / b,
                    "eq" => truth(a == b),
                    "ne" => truth(a != b),
                    "gt" => truth(a > b),
                    "ge" => truth(a >= b),
                    "lt" => truth(a < b),
                    "le" => truth(a <= b),
                    "and" => truth(a != 0.0 && b != 0.0),
                    "or" => truth(a != 0.0 || b != 0.0),
                    _ => return None,
                });
            }
        }
        if stack.len() > 100 {
            return None;
        }
    }
    blocks.is_empty().then_some(())
}

fn written(ops: &[Op], out: &mut String) {
    out.push_str("{ ");
    for op in ops {
        match op {
            Op::Number(_, s) => out.push_str(s),
            Op::Do(name) => out.push_str(name),
            Op::Block(b) => {
                written(b, out);
                continue;
            }
        }
        out.push(' ');
    }
    out.push_str("} ");
}

fn within(mut v: Vec<f64>, range: &[f64]) -> Vec<f64> {
    v.iter_mut().zip(range.chunks_exact(2)).for_each(|(v, r)| *v = v.max(r[0]).min(r[1]));
    v
}

impl Function {
    fn read(object: &Object) -> Result<Function> {
        let odd = "a gradient's function of this kind";
        let dict = match object {
            Object::Dict(d) => d.clone(),
            Object::Stream(s) => s.dict().clone(),
            Object::Array(a) => {
                let parts = a.iter::<Object>().map(|o| Function::read(&o)).collect::<Result<Vec<_>>>()?;
                if ![1, 3].contains(&parts.len()) || parts.iter().any(|p| p.components() != 1 || matches!(p, Function::Each(_))) {
                    return fail(odd);
                }
                // (One alone CoreGraphics doesn't draw.)
                return if parts.len() == 3 { Ok(Function::Each(parts)) } else { fail(odd) };
            }
            _ => return fail(odd),
        };
        if numbers_of(&dict, b"Domain").is_none_or(|d| d != [0.0, 1.0]) {
            return fail(odd);
        }
        let range = if dict.contains_key(b"Range") {
            let r = numbers_of(&dict, b"Range").ok_or(odd)?;
            if r.is_empty() || r.len() % 2 != 0 || r.chunks_exact(2).any(|r| !(0.0 <= r[0] && r[0] <= r[1] && r[1] <= 1.0)) {
                return fail(odd);
            }
            Some(r)
        } else {
            None
        };
        let bytes = |s: &Stream| s.decoded().map(|d| d.into_owned()).map_err(|_| odd.to_string());
        let function = match (dict.get::<i64>(b"FunctionType"), object) {
            (Some(4), Object::Stream(s)) => Function::Calculator(program(&bytes(s)?)?, range.clone().ok_or(odd)?),
            (Some(0), Object::Stream(s)) => {
                let range = range.clone().ok_or(odd)?;
                let size = numbers_of(&dict, b"Size").filter(|s| s.len() == 1 && s[0] >= 2.0 && s[0] <= 65536.0 && s[0].fract() == 0.0).ok_or(odd)?[0] as usize;
                let encode = if dict.contains_key(b"Encode") { numbers_of(&dict, b"Encode").and_then(|e| e.try_into().ok()).ok_or(odd)? } else { [0.0, size as f64 - 1.0] };
                let decode = if dict.contains_key(b"Decode") { numbers_of(&dict, b"Decode").filter(|d| d.len() == range.len()).ok_or(odd)? } else { range.clone() };
                let samples = bytes(s)?;
                if dict.get::<i64>(b"BitsPerSample") != Some(8) || dict.contains_key(b"Order") && dict.get::<i64>(b"Order") != Some(1) || encode != [0.0, size as f64 - 1.0] || decode != range || samples.len() != size * range.len() / 2 {
                    return fail(odd);
                }
                Function::Sampled { size, range, encode, decode, samples }
            }
            (Some(2), _) => {
                let power = numbers_of_one(&dict, b"N").ok_or(odd)?;
                let ends = |key: &[u8], none: f64| if dict.contains_key(key) { numbers_of(&dict, key).ok_or(odd) } else { Ok(vec![none]) };
                let (from, to) = (ends(b"C0", 0.0)?, ends(b"C1", 1.0)?);
                if power != 1.0 || from.len() != to.len() {
                    return fail(odd);
                }
                Function::Exponential { from, to, power, range: range.clone() }
            }
            (Some(3), _) => {
                let parts = dict.get::<hayro::hayro_syntax::object::Array>(b"Functions").ok_or(odd)?.iter::<Object>().map(|o| Function::read(&o)).collect::<Result<Vec<_>>>()?;
                let (bounds, encode) = (numbers_of(&dict, b"Bounds").ok_or(odd)?, numbers_of(&dict, b"Encode").ok_or(odd)?);
                let ends: Vec<f64> = std::iter::once(0.0).chain(bounds.iter().copied()).chain([1.0]).collect();
                if parts.is_empty() || bounds.len() + 1 != parts.len() || encode.len() != parts.len() * 2 || ends.windows(2).any(|e| e[0] >= e[1]) || parts.iter().any(|p| p.components() != parts[0].components() || matches!(p, Function::Each(_))) {
                    return fail(odd);
                }
                Function::Stitched { parts, bounds, encode, range: range.clone() }
            }
            _ => return fail(odd),
        };
        if range.is_some_and(|r| r.len() != function.components() * 2) || function.at(0.5, false).is_none() {
            return fail(odd);
        }
        Ok(function)
    }

    fn components(&self) -> usize {
        match self {
            Function::Calculator(_, range) | Function::Sampled { range, .. } => range.len() / 2,
            Function::Exponential { from, .. } => from.len(),
            Function::Stitched { parts, .. } => parts[0].components(),
            Function::Each(parts) => parts.len(),
        }
    }

    /// Its value: `fused` as a table of it is written, each sum of a product
    /// rounded once, and otherwise as it's drawn.
    fn at(&self, t: f64, fused: bool) -> Option<Vec<f64>> {
        let sum = |a: f64, b: f64, c: f64| if fused { a.mul_add(b, c) } else { a * b + c };
        let (v, range) = match self {
            Function::Calculator(ops, range) => {
                let mut stack = vec![t];
                run(ops, &mut stack)?;
                (stack.split_off(stack.len().checked_sub(range.len() / 2)?), Some(range))
            }
            Function::Sampled { size, range, samples, .. } => {
                let n = range.len() / 2;
                let place = t * (*size as f64 - 1.0);
                let i = (place.floor() as usize).min(size - 2);
                let part = place - i as f64;
                let one = |i: usize, c: usize| samples[i * n + c] as f64;
                let v = (0..n).map(|c| range[c * 2] + sum(one(i, c), 1.0 - part, one(i + 1, c) * part) * (range[c * 2 + 1] - range[c * 2]) / 255.0);
                (v.collect(), Some(range))
            }
            Function::Exponential { from, to, range, .. } => (from.iter().zip(to).map(|(a, b)| sum(t, b - a, *a)).collect(), range.as_ref()),
            Function::Stitched { parts, bounds, encode, range } => {
                let i = bounds.iter().filter(|b| t >= **b).count();
                let (lo, hi) = (if i == 0 { 0.0 } else { bounds[i - 1] }, bounds.get(i).copied().unwrap_or(1.0));
                let (a, b) = (encode[i * 2], encode[i * 2 + 1]);
                (parts[i].at((a + (t - lo) * (b - a) / (hi - lo)).clamp(0.0, 1.0), fused)?, range.as_ref())
            }
            Function::Each(parts) => (parts.iter().map(|p| Some(p.at(t, fused)?[0])).collect::<Option<_>>()?, None),
        };
        let v = range.map_or(v.clone(), |r| within(v, r));
        v.iter().all(|v| v.is_finite()).then_some(v)
    }

    /// Whether it's written as a table of its values.
    pub fn tabled(&self) -> bool {
        !matches!(self, Function::Calculator(..) | Function::Sampled { .. })
    }

    /// Its stream as CoreGraphics writes it: a calculator token by token, a
    /// table as it is, and any other as a table of 4,095 or 4,096 bytes over the
    /// range of its values (or that it says).
    pub fn write(&self) -> Result<(String, Vec<u8>)> {
        let list = |v: &[f64]| v.iter().map(|v| number(*v)).collect::<Result<Vec<_>>>().map(|v| v.join(" "));
        match self {
            Function::Calculator(ops, range) => {
                let mut text = String::new();
                written(&simplified(ops)?, &mut text);
                text.truncate(text.len() - 1);
                Ok((format!("/FunctionType 4 /Domain [ 0 1 ] /Range [ {} ] ", list(range)?), text.into_bytes()))
            }
            Function::Sampled { size, range, encode, decode, samples } => {
                let range = list(range)?;
                Ok((format!("/Range [ {range} ] /Order 1 /Decode [ {} ] /BitsPerSample 8 /Domain [ 0 1 ] /Encode [ {} ] /FunctionType 0 /Size [ {size} ] ", list(decode)?, list(encode)?), samples.clone()))
            }
            Function::Each(_) | Function::Exponential { .. } | Function::Stitched { .. } => {
                let n = self.components();
                let size = 4096 / n;
                let rows: Vec<Vec<f64>> = (0..size).map(|i| self.at(i as f64 * (1.0 / (size - 1) as f64), true)).collect::<Option<_>>().ok_or("a gradient's function without a value")?;
                let said = match self {
                    Function::Exponential { range, .. } | Function::Stitched { range, .. } => range.clone(),
                    _ => None,
                };
                let range = said.unwrap_or_else(|| (0..n).flat_map(|c| rows.iter().fold([f64::MAX, f64::MIN], |r, v| [r[0].min(v[c]), r[1].max(v[c])])).collect());
                let mut samples = Vec::with_capacity(size * n);
                for (v, r) in rows.iter().flat_map(|row| row.iter().zip(range.chunks_exact(2))) {
                    let level = if r[1] > r[0] { (v - r[0]) / (r[1] - r[0]) * 255.0 } else { 0.0 };
                    // (An exact half goes up. How the numbers are read, the one
                    // rounding of `mul_add` and the step's own decide which are:
                    // 2,321 of our own pages' ties.)
                    samples.push((level + 0.5).floor() as u8);
                }
                Ok((format!("/FunctionType 0 /BitsPerSample 8 /Size [ {size} ] /Domain [ 0 1 ] /Range [ {} ] ", list(&range)?), samples))
            }
        }
    }
}

fn numbers_of_one(dict: &Dict, key: &[u8]) -> Option<f64> {
    dict.get::<f64>(key)
}

/// An axial or a radial shading.
#[derive(Clone, Debug)]
pub struct Shading {
    /// Its colours' space, a number of `crate::pdf`'s.
    pub space: usize,
    /// Two points, or two circles.
    pub coords: Vec<f64>,
    pub extend: [bool; 2],
    pub function: Function,
}

impl Shading {
    /// Reads one, `space` its space's number and components.
    pub fn read(dict: &Dict, (space, components): (usize, usize)) -> Result<Shading> {
        let odd = "a gradient of this kind";
        for key in dict.keys() {
            if !["ShadingType", "ColorSpace", "Coords", "Domain", "Extend", "Function", "AntiAlias", "Type"].contains(&key.as_str()) || key.as_str() == "AntiAlias" && dict.get::<bool>(b"AntiAlias") != Some(false) {
                return fail(&format!("the key {} of a gradient", key.as_str()));
            }
        }
        let radial = match dict.get::<i64>(b"ShadingType") {
            Some(2) => false,
            Some(3) => true,
            _ => return fail(odd),
        };
        let coords = numbers_of(dict, b"Coords").filter(|c| c.len() == if radial { 6 } else { 4 }).ok_or(odd)?;
        if dict.contains_key(b"Domain") && numbers_of(dict, b"Domain").is_none_or(|d| d != [0.0, 1.0]) {
            return fail(odd);
        }
        let extend = if dict.contains_key(b"Extend") {
            let e: Vec<bool> = dict.get::<hayro::hayro_syntax::object::Array>(b"Extend").ok_or(odd)?.iter::<bool>().collect();
            e.try_into().map_err(|_| odd)?
        } else {
            [false; 2]
        };
        let function = Function::read(&dict.get::<Object>(b"Function").ok_or(odd)?)?;
        if function.components() != components {
            return fail(odd);
        }
        Ok(Shading { space, coords, extend, function })
    }

    /// The gradient in the pixels of a canvas at `scale` with its lower left
    /// corner at `at`, its own space taken to the page's by `matrix`.
    /// None where that isn't known. Its table is the one `kept`, of so many
    /// entries, where that's large enough.
    pub fn gradient(&self, matrix: &Matrix, scale: f64, at: (usize, usize), kept: Option<usize>) -> Option<Gradient> {
        let m = multiply(matrix, &[scale, 0.0, 0.0, scale, -(at.0 as f64), -(at.1 as f64)]);
        let [a, b, c, d, ..] = m;
        let colour = |t: f64| {
            let v = self.function.at(t, false)?;
            let v = if v.len() == 1 { [v[0]; 3] } else { [v[0], v[1], v[2]] };
            Some([v[0], v[1], v[2], 1.0])
        };
        // (A grey one is off by a last bit or two in some 1 of 50.)
        let margin = if self.function.components() == 1 { 4e-5 } else { 0.0 };
        let (length, axis, circle) = match self.coords[..] {
            [x0, y0, x1, y1] => {
                let (start, end) = (apply(&m, (x0, y0)), apply(&m, (x1, y1)));
                let along = (end.0 - start.0, end.1 - start.1);
                let (dx, dy) = (x1 - x0, y1 - y0);
                (along.0.hypot(along.1), Axis { start, along, across: (c * dx - a * dy, d * dx - b * dy) }, None)
            }
            [x0, y0, r0, x1, y1, r1] if r0 == 0.0 && (x0, y0) == (x1, y1) && r1 > 0.0 => {
                let i = invert(&m);
                (r1 * a.hypot(b), Axis::default(), Some(([i[0], i[2], i[4], i[1], i[3], i[5]], (x1, y1), r1)))
            }
            _ => return None,
        };
        if length == 0.0 || !length.is_finite() {
            return None;
        }
        Gradient::shaded(&colour, self.extend, margin, length, axis, circle, kept)
    }

    /// The corners in those pixels of what it paints of a box (left, bottom,
    /// right, top), where that counts: an axis that isn't extended either way
    /// ends across it, as far as the box goes in the gradient's own space, and
    /// a circle that isn't ends at the square around it, as far as the box
    /// goes there; extended one way they count as if they were both (1,195
    /// pages of ours that end both ways and 546 one way, by where their dither
    /// starts).
    pub fn corners(&self, matrix: &Matrix, scale: f64, at: (usize, usize), over: [f64; 4]) -> Option<[(f64, f64); 4]> {
        let m = multiply(matrix, &[scale, 0.0, 0.0, scale, -(at.0 as f64), -(at.1 as f64)]);
        if self.extend != [false, false] {
            return None;
        }
        let i = invert(&m);
        let own = [(over[0], over[1]), (over[2], over[1]), (over[2], over[3]), (over[0], over[3])].map(|p| apply(&i, p));
        let span = |of: &dyn Fn(f64, f64) -> f64| own.iter().fold((f64::MAX, f64::MIN), |b, p| (b.0.min(of(p.0, p.1)), b.1.max(of(p.0, p.1))));
        match self.coords[..] {
            [x0, y0, x1, y1] => {
                let (dx, dy) = (x1 - x0, y1 - y0);
                // How far the box's corners are to either side of the axis.
                let (low, high) = span(&|x, y| ((y - y0) * dx - (x - x0) * dy) / (dx * dx + dy * dy));
                Some([(0.0, low), (1.0, low), (1.0, high), (0.0, high)].map(|(t, s)| apply(&m, (x0 + t * dx - s * dy, y0 + t * dy + s * dx))))
            }
            [.., x, y, r] => {
                let ((left, right), (low, high)) = (span(&|x, _| x), span(&|_, y| y));
                let (left, right, low, high) = (left.max(x - r), right.min(x + r), low.max(y - r), high.min(y + r));
                Some([(left, low), (right, low), (right, high), (left, high)].map(|p| apply(&m, p)))
            }
            _ => None,
        }
    }
}
