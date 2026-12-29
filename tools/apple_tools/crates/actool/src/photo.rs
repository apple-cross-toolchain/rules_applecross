//! A JPEG's pixels as CoreGraphics decodes them.
//!
//! Every rule here was measured from what the public CGContextDrawPDFPage
//! draws of JPEGs of our own, made from coefficients we chose
//! (docs/clean-room/actool.md, "JPEGs in PDFs"). What wasn't measured is
//! refused.

/// A decoded picture: one component (grey) or three (red, green and blue).
#[derive(Debug, PartialEq)]
pub struct Photo {
    pub width: usize,
    pub height: usize,
    pub components: usize,
    pub data: Vec<u8>,
}

type Block = [i32; 64];

fn unsupported(what: &str) -> String {
    format!("a JPEG with {what} in a PDF is not supported by this actool")
}

const ZIGZAG: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51,
    58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// A Huffman table: for each length its first code, how many there are, and
/// where its symbols start.
struct Codes {
    lengths: [(u32, u32, usize); 16],
    symbols: Vec<u8>,
}

impl Codes {
    fn new(counts: &[u8], symbols: &[u8]) -> Option<Codes> {
        let (mut code, mut at) = (0u32, 0);
        let mut lengths = [(0, 0, 0); 16];
        for (i, &n) in counts.iter().enumerate() {
            lengths[i] = (code, n as u32, at);
            code += n as u32;
            // One of all ones isn't allowed.
            if n > 0 && code >= 1 << (i + 1) {
                return None;
            }
            code <<= 1;
            at += n as usize;
        }
        Some(Codes { lengths, symbols: symbols.to_vec() })
    }
}

/// The bits of a scan, up to the marker after it.
struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
    held: u32,
    left: u32,
}

impl Bits<'_> {
    fn bit(&mut self) -> Option<u32> {
        if self.left == 0 {
            let b = *self.bytes.get(self.at)?;
            self.at += 1;
            if b == 0xff {
                // A marker where there should be bits: cut short.
                if self.bytes.get(self.at) != Some(&0) {
                    return None;
                }
                self.at += 1;
            }
            (self.held, self.left) = (b as u32, 8);
        }
        self.left -= 1;
        Some(self.held >> self.left & 1)
    }

    /// Past the marker between two intervals, the one of this number.
    fn restart(&mut self, number: usize) -> Option<()> {
        self.left = 0;
        (self.bytes.get(self.at..self.at + 2)? == [0xff, 0xd0 + number as u8]).then(|| self.at += 2)
    }

    fn symbol(&mut self, codes: &Codes) -> Option<u8> {
        let mut code = 0;
        for &(first, n, at) in &codes.lengths {
            code = code << 1 | self.bit()?;
            if code >= first && code - first < n {
                return codes.symbols.get(at + (code - first) as usize).copied();
            }
        }
        None
    }

    /// A number of so many bits, where those that start with a 0 are below 0.
    fn number(&mut self, bits: u32) -> Option<i32> {
        let mut v = 0i32;
        for _ in 0..bits {
            v = v << 1 | self.bit()? as i32;
        }
        Some(if bits > 0 && v < 1 << (bits - 1) { v - (1 << bits) + 1 } else { v })
    }
}

/// What the inverse transform multiplies a coefficient by, 12 bits below the
/// point: about 4 over the scales of the usual fast transform (Arai, Agui and
/// Nakajima's) both ways, the last row and column halved. Each of them was found
/// from the levels drawn, not worked out.
#[rustfmt::skip]
const INVERSE: [i64; 64] = [
    16384, 11813, 12540, 13933, 16384, 20854, 30274, 29692,
    11813, 8517, 9042, 10046, 11813, 15035, 21828, 21408,
    12540, 9042, 9598, 10664, 12540, 15961, 23172, 22726,
    13933, 10046, 10664, 11849, 13933, 17734, 25745, 25250,
    16384, 11813, 12540, 13933, 16384, 20854, 30274, 29692,
    20854, 15035, 15961, 17734, 20854, 26542, 38533, 37792,
    30274, 21828, 23172, 25745, 30274, 38533, 55941, 54864,
    29692, 21408, 22726, 25250, 29692, 37792, 54864, 53809,
];

/// And what the forward transform's results are, 14 bits below the point: an
/// eighth over the scales, rounded.
#[rustfmt::skip]
const FORWARD: [i64; 64] = [
    2048, 1477, 1567, 1742, 2048, 2607, 3784, 7423,
    1477, 1065, 1130, 1256, 1477, 1879, 2728, 5352,
    1567, 1130, 1200, 1333, 1567, 1995, 2896, 5681,
    1742, 1256, 1333, 1481, 1742, 2217, 3218, 6313,
    2048, 1477, 1567, 1742, 2048, 2607, 3784, 7423,
    2607, 1879, 1995, 2217, 2607, 3318, 4816, 9448,
    3784, 2728, 2896, 3218, 3784, 4816, 6992, 13716,
    7423, 5352, 5681, 6313, 7423, 9448, 13716, 26905,
];

/// A dequantized coefficient as the inverse transform takes it.
fn scaled(i: usize, v: i32) -> i32 {
    ((v as i64 * INVERSE[i] + 2048) >> 12).clamp(-(1 << 20), 1 << 20) as i32
}

/// A product with a factor of 15 bits below the point, rounded.
fn by(v: i32, k: i32) -> i32 {
    ((v as i64 * k as i64 + 16384) >> 15) as i32
}

const C2: i32 = 12540;
const C3: i32 = 17734;
const C4: i32 = 42813;
const C5: i32 = 23170;

/// The largest number the 16-bit steps are let reach. CoreGraphics' wrap at
/// 32768, which only coefficients far from a picture's do.
const LARGEST: i32 = 32000;

/// Eight values through the inverse transform, `step` apart; whether all of it
/// stays in 16 bits.
fn inverse(v: &mut Block, at: usize, step: usize) -> bool {
    let mut top = 0;
    let mut s = |v: i32| {
        top = top.max(v.abs());
        v
    };
    let y: [i32; 8] = std::array::from_fn(|i| v[at + i * step]);
    let y7 = s(2 * y[7]);
    let (a, b, c, d) = (s(y[1] + y7), s(y[1] - y7), s(y[5] + y[3]), s(y[5] - y[3]));
    let t7 = s(a + c);
    let t11 = by(s(a - c), C5);
    let z = by(s(d + b), C2);
    let c4 = s(by(b, C4));
    let (t10, t12) = (s(by(d, C3) + z), s(c4 - z));
    let (t5, t6, t7) = (s(t10 + t11), s(t11 + t12), s(t7 + t12));
    let p = s(y[2] + y[6]);
    let q = by(s(y[2] - y[6]), C5);
    let (e0, e1, p) = (s(y[0] + y[4]), s(y[0] - y[4]), s(p + q));
    let (s0, s3, s1, s2) = (s(e0 + p), s(e0 - p), s(e1 + q), s(e1 - q));
    let out = [s0 + t7, s1 + t6, s2 + t5, s3 + t10, s3 - t10, s2 - t5, s1 - t6, s0 - t7];
    for (i, o) in out.into_iter().enumerate() {
        v[at + i * step] = s(o);
    }
    top <= LARGEST
}

/// Eight values through the forward transform, `step` apart.
fn forward(v: &mut Block, at: usize, step: usize) {
    let y: [i32; 8] = std::array::from_fn(|i| v[at + i * step]);
    let sum = |i: usize| y[i] + y[7 - i];
    let less = |i: usize| y[i] - y[7 - i];
    let (b0, b3, b1, b2) = (sum(0) + sum(3), sum(0) - sum(3), sum(1) + sum(2), sum(1) - sum(2));
    let z = by(b2 + b3, C5);
    let (c0, c1, c2) = (less(3) + less(2), less(2) + less(1), less(1) + less(0));
    let z5 = by(c0 - c2, C2);
    let (z2, z4, z3) = (by(c0, C3) + z5, by(c2, C4) + z5, by(c1, C5));
    let (z11, z13) = (less(0) + z3, less(0) - z3);
    for (i, o) in [b0 + b1, z11 + z4, b3 + z, z13 - z2, b0 - b1, z13 + z2, b3 - z, z11 - z4].into_iter().enumerate() {
        v[at + i * step] = o;
    }
}

/// The levels of coefficients the inverse transform takes: across first, then
/// down. None where it leaves 16 bits.
fn levels(mut v: Block) -> Option<Block> {
    let mut whole = v.iter().all(|c| c.abs() <= LARGEST);
    for i in 0..8 {
        whole = whole && inverse(&mut v, 8 * i, 1);
    }
    for i in 0..8 {
        whole = whole && inverse(&mut v, i, 8);
    }
    whole.then(|| v.map(|c| (((c + 16) >> 5) + 128).clamp(0, 255)))
}

/// The pixels with their neighbours up, down, left and right, those in the block.
fn neighbours(i: usize) -> impl Iterator<Item = usize> {
    let (y, x) = (i / 8, i % 8);
    [(y > 0).then(|| i - 8), (y < 7).then(|| i + 8), (x > 0).then(|| i - 1), (x < 7).then(|| i + 1)].into_iter().flatten()
}

/// The levels of a block of the grey or the brightness, coefficients as they
/// stand in the file with their table: smoothed on either side of an edge
/// where it has one and is coarse enough to ring.
fn bright(block: &Block, table: &[i32; 64]) -> Option<Block> {
    let file: Block = std::array::from_fn(|i| scaled(i, block[i] * table[i]));
    let plain = levels(file)?;
    // A coarse table, and a coefficient on the seventh diagonal or past it.
    if table[0] < 4 || !(0..64).any(|i| i / 8 + i % 8 >= 6 && block[i] != 0) {
        return Some(plain);
    }
    let (low, high) = (*plain.iter().min()?, *plain.iter().max()?);
    if high - low < 32 {
        return Some(plain);
    }
    // The pixels on either side of the middle; one whose neighbours are all on
    // its own is smoothed. A block with many that aren't is a texture.
    let middle = (high + low) >> 1;
    let above: [bool; 64] = plain.map(|v| v > middle);
    let inside: [bool; 64] = std::array::from_fn(|i| neighbours(i).all(|n| above[n] == above[i]));
    let turns = (0..56).filter(|&i| above[i] != above[i + 8]).count();
    if inside.iter().filter(|w| **w).count() <= 32 || turns > 12 {
        return Some(plain);
    }
    let mut v: Block = std::array::from_fn(|i| {
        if !inside[i] {
            return plain[i] - 128;
        }
        let (sum, n) = neighbours(i).fold((plain[i], 1), |(s, n), j| (s + plain[j], n + 1));
        (2 * sum + n) / (2 * n) - 128
    });
    // Back to coefficients, down first, and none but the mean's may leave what
    // the file's could have been rounded from.
    for i in 0..8 {
        forward(&mut v, i, 8);
    }
    for i in 0..8 {
        forward(&mut v, 8 * i, 1);
    }
    levels(std::array::from_fn(|i| {
        if i == 0 {
            return file[0];
        }
        let c = ((v[i] as i64 * FORWARD[i] + 8192) >> 14) as i32;
        let half = scaled(i, table[i]) >> 1;
        scaled(i, c).clamp(file[i] - half, file[i] + half)
    }))
}

/// A block of a colour difference made twice as large each way: of every
/// pixel nine parts, of the nearer one beside and the one above or below three
/// each and of the one between those one, none from another block.
fn doubled(c: &Block, y: usize, x: usize) -> i32 {
    let near = |v: usize| if v % 2 == 0 { (v / 2).saturating_sub(1) } else { (v / 2 + 1).min(7) };
    let row = |x: usize| 3 * c[y / 2 * 8 + x] + c[near(y) * 8 + x];
    (3 * row(x / 2) + row(near(x)) + 7 + (x % 2) as i32) >> 4
}

struct Part {
    id: u8,
    table: usize,
    codes: (usize, usize),
    /// Its blocks each way in a unit of the scan.
    size: usize,
}

/// The pixels of a JPEG: baseline, grey or of brightness and two colour
/// differences, these as large or half as large each way.
pub fn decode(j: &[u8]) -> Result<Photo, String> {
    decode_at(j, 1)
}

/// The levels of a k by k picture of a block, from its first k by k coefficients.
fn reduced(block: &Block, table: &[i32; 64], k: usize) -> Block {
    let c = |v: usize, u: usize| block[v * 8 + u] * table[v * 8 + u];
    let mut out = [0; 64];
    let level = |v: i32| (((v + 4) >> 3) + 128).clamp(0, 255);
    match k {
        1 => out[0] = level(c(0, 0)),
        2 => {
            let [a, b, d, e] = [c(0, 0), c(0, 1), c(1, 0), c(1, 1)];
            (out[0], out[1], out[8], out[9]) = (level(a + b + d + e), level(a - b + d - e), level(a + b - d - e), level(a - b - d + e));
        }
        _ => {
            let four = |y: [i32; 4]| {
                let z = by(y[1] + y[3], 17734);
                let (even, odd) = (z + by(y[1], 25080), z - by(y[3], 60547));
                let (a, b) = (y[0] + y[2], y[0] - y[2]);
                [a + even, b + odd, b - odd, a - even]
            };
            let mut t = [[0; 4]; 4];
            for u in 0..4 {
                let col = four([c(0, u), c(1, u), c(2, u), c(3, u)]);
                (0..4).for_each(|y| t[y][u] = col[y]);
            }
            for (y, row) in t.into_iter().enumerate() {
                for (x, v) in four(row).into_iter().enumerate() {
                    out[y * 8 + x] = level(v);
                }
            }
        }
    }
    out
}

pub fn decode_at(j: &[u8], by: usize) -> Result<Photo, String> {
    let broken = || "a JPEG in a PDF this actool can't read".to_string();
    let be = |b: &[u8]| u16::from_be_bytes([b[0], b[1]]) as usize;
    if !j.starts_with(&[0xff, 0xd8]) {
        return Err(broken());
    }
    let mut tables: [Option<[i32; 64]>; 4] = [None; 4];
    let mut codes: [[Option<Codes>; 4]; 2] = Default::default();
    let (mut size, mut parts) = ((0, 0), Vec::<Part>::new());
    let (mut adobe, interval) = (None, 0usize);
    let mut i = 2;
    let scan = loop {
        let head = j.get(i..i + 4).filter(|h| h[0] == 0xff).ok_or_else(broken)?;
        let (marker, len) = (head[1], be(&head[2..]));
        let body = j.get(i + 4..(i + 2 + len).max(i + 4)).filter(|_| len >= 2).ok_or_else(broken)?;
        i += 2 + len;
        match marker {
            0xe0 if body.starts_with(b"JFIF\0") => {}
            0xe1 | 0xe2 | 0xed => {}
            // Whether the three are brightness and colour differences.
            0xee if body.len() == 12 && body.starts_with(b"Adobe") => adobe = Some(body[11]),
            0xdd if body == [0, 0] => {}
            0xdb => {
                let mut b = body;
                while let Some((&kind, rest)) = b.split_first() {
                    if kind > 3 || rest.len() < 64 {
                        return Err(unsupported("tables of this kind"));
                    }
                    let mut table = [0; 64];
                    for (v, &z) in rest.iter().zip(&ZIGZAG) {
                        table[z as usize] = *v as i32;
                    }
                    if table.contains(&0) {
                        return Err(broken());
                    }
                    tables[kind as usize] = Some(table);
                    b = &rest[64..];
                }
            }
            0xc4 => {
                let mut b = body;
                while !b.is_empty() {
                    let (kind, counts) = (b[0], b.get(1..17).ok_or_else(broken)?);
                    let n = counts.iter().map(|c| *c as usize).sum::<usize>();
                    let symbols = b.get(17..17 + n).ok_or_else(broken)?;
                    if kind & 0xec != 0 {
                        return Err(broken());
                    }
                    codes[(kind >> 4) as usize][(kind & 3) as usize] = Some(Codes::new(counts, symbols).ok_or_else(broken)?);
                    b = &b[17 + n..];
                }
            }
            0xc0 if parts.is_empty() => {
                if body.len() < 6 || body.len() != 6 + 3 * body[5] as usize {
                    return Err(broken());
                }
                size = (be(&body[3..]), be(&body[1..]));
                if body[0] != 8 || size.0 == 0 || size.1 == 0 || size.0 > 20_000 || size.1 > 20_000 {
                    return Err(unsupported("a frame of this kind"));
                }
                // (Over this most are drawn in another way.)
                if size.0 * size.1 > 1_000_000 {
                    return Err(unsupported("more than a million pixels"));
                }
                let mut each = body[6..].chunks(3).map(|c| (c[0], c[1], c[2] as usize));
                let all: Vec<_> = each.by_ref().collect();
                // Numbered from 0 or 1.
                let numbered = all.iter().enumerate().all(|(i, c)| c.0 as usize == i + all[0].0 as usize) && all[0].0 <= 1;
                if !numbered || !matches!(all.iter().map(|c| c.1).collect::<Vec<_>>()[..], [0x11] | [0x11, 0x11, 0x11] | [0x22, 0x11, 0x11]) {
                    return Err(unsupported("components of this kind"));
                }
                parts = all.iter().map(|c| Part { id: c.0, table: c.2, codes: (0, 0), size: (c.1 & 15) as usize }).collect();
            }
            0xda => {
                let n = parts.len();
                if n == 0 || body.len() != 4 + 2 * n || body[0] as usize != n || body[1 + 2 * n..] != [0, 63, 0] {
                    return Err(unsupported("scans of this kind"));
                }
                for (part, b) in parts.iter_mut().zip(body[1..].chunks(2)) {
                    if part.id != b[0] || b[1] & 0xcc != 0 {
                        return Err(unsupported("scans of this kind"));
                    }
                    part.codes = ((b[1] >> 4) as usize, (b[1] & 15) as usize);
                }
                break &j[i..];
            }
            0xc1..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf => return Err(unsupported("a compression other than the baseline")),
            m => return Err(unsupported(&format!("the marker {m:#04x}"))),
        }
    };
    let as_is = match (adobe, parts.len()) {
        (None | Some(0), 1) | (None | Some(1), 3) => false,
        (Some(0), 3) if parts[0].size == 1 => true,
        _ => return Err(unsupported("components of this kind")),
    };
    let (width, height) = size;
    let unit = 8 * parts[0].size;
    let (across, down) = (width.div_ceil(unit), height.div_ceil(unit));
    let _ = 0;
    // A block is two bits at the least: no more memory than the file is worth.
    if across * down > scan.len().saturating_mul(4) {
        return Err(broken());
    }
    let mut bits = Bits { bytes: scan, at: 0, held: 0, left: 0 };
    let colour = parts.len() == 3;
    let (full_w, full_h) = (width, height);
    let (width, height) = (width.div_ceil(by), height.div_ceil(by));
    let mut data = vec![0u8; width * height * parts.len()];
    let mut last = [0i32; 3];
    let read = |bits: &mut Bits, last: &mut [i32; 3], p: usize| -> Result<Block, String> {
        let part = &parts[p];
        let table = tables.get(part.table).and_then(|t| t.as_ref()).ok_or_else(broken)?;
        let (dc, ac) = (codes[0][part.codes.0].as_ref().ok_or_else(broken)?, codes[1][part.codes.1].as_ref().ok_or_else(broken)?);
        let mut block = [0; 64];
        let size = bits.symbol(dc).filter(|s| *s <= 11).ok_or_else(broken)?;
        last[p] += bits.number(size as u32).ok_or_else(broken)?;
        // What a picture's can't go past.
        if last[p].abs() > 2048 {
            return Err(broken());
        }
        block[0] = last[p];
        let mut k = 1;
        while k < 64 {
            let s = bits.symbol(ac).ok_or_else(broken)?;
            let (run, size) = ((s >> 4) as usize, s & 15);
            match (run, size) {
                (0, 0) => break,
                (15, 0) => k += 16,
                (_, 0) | (_, 11..) => return Err(broken()),
                _ => {
                    k += run;
                    let v = bits.number(size as u32).ok_or_else(broken)?;
                    *block.get_mut(*ZIGZAG.get(k).ok_or_else(broken)? as usize).ok_or_else(broken)? = v;
                    k += 1;
                }
            }
        }
        if k > 64 {
            return Err(broken());
        }
        let odd = || unsupported("coefficients this large");
        if by > 1 {
            let k = if p > 0 && parts[0].size == 2 { (16 / by).min(8) } else { 8 / by };
            if k < 8 {
                return Ok(reduced(&block, table, k));
            }
        }
        if p == 0 && !as_is && full_w.max(full_h) <= 640 {
            return bright(&block, table).ok_or_else(odd);
        }
        levels(std::array::from_fn(|i| scaled(i, block[i] * table[i]))).ok_or_else(odd)
    };
    for my in 0..down {
        for mx in 0..across {
            let done = my * across + mx;
            if interval > 0 && done > 0 && done % interval == 0 {
                bits.restart((done / interval - 1) % 8).ok_or_else(broken)?;
                last = [0; 3];
            }
            let n = unit / 8;
            let mut lights = [[0; 64]; 4];
            for light in &mut lights[..n * n] {
                *light = read(&mut bits, &mut last, 0)?;
            }
            let differences = if colour { [read(&mut bits, &mut last, 1)?, read(&mut bits, &mut last, 2)?] } else { [[0; 64]; 2] };
            let unit = unit / by;
            let _ = (full_w, full_h);
            for y in 0..unit.min(height - my * unit) {
                for x in 0..unit.min(width - mx * unit) {
                    let e = 8 / by;
                    let l = lights[y / e * n + x / e][y % e * 8 + x % e];
                    let at = (my * unit + y) * width + mx * unit + x;
                    if !colour {
                        data[at] = l as u8;
                        continue;
                    }
                    if as_is {
                        data[3 * at..3 * at + 3].copy_from_slice(&[l, differences[0][y * 8 + x], differences[1][y * 8 + x]].map(|v| v as u8));
                        continue;
                    }
                    let [b, r] = differences.map(|c| if n == 2 && by == 1 { doubled(&c, y, x) } else { c[y * 8 + x] } - 128);
                    let rgb = [179 * r, -44 * b - 91 * r, 227 * b].map(|d| (l + ((d + 64) >> 7)).clamp(0, 255) as u8);
                    data[3 * at..3 * at + 3].copy_from_slice(&rgb);
                }
            }
        }
    }
    // Then the end, and nothing between.
    if scan[bits.at..] != [0xff, 0xd9] {
        return Err(unsupported("something after its picture"));
    }
    Ok(Photo { width, height, components: parts.len(), data })
}

/// Colours as they come back from being multiplied by their alpha, in whole
/// numbers both ways: 0 where it is 0.
pub fn through(data: &mut [u8], alpha: &[u8], components: usize) {
    for (c, &a) in data.chunks_mut(components).zip(alpha) {
        let a = a as u32;
        for v in c {
            let times = (2 * a * *v as u32 + 255) / 510;
            *v = if a == 0 { 0 } else { ((510 * times + a) / (2 * a)).min(255) as u8 };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Decodes every JPEG of a file of them (lengths first, big-endian) and
    /// writes size, components and pixels after one another: the comparison
    /// with the pixels drawn is made outside.
    #[test]
    #[ignore = "wants PHOTOS_IN and PHOTOS_OUT"]
    fn many() {
        let bytes = std::fs::read(std::env::var("PHOTOS_IN").unwrap()).unwrap();
        let (mut b, mut out) = (&bytes[..], Vec::new());
        while !b.is_empty() {
            let n = u32::from_be_bytes(b[..4].try_into().unwrap()) as usize;
            match decode(&b[4..4 + n]) {
                Ok(p) => {
                    out.extend([p.width as u32, p.height as u32, p.components as u32].iter().flat_map(|v| v.to_be_bytes()));
                    out.extend(p.data);
                }
                Err(_) => out.extend([0; 12]),
            }
            b = &b[4 + n..];
        }
        std::fs::write(std::env::var("PHOTOS_OUT").unwrap(), out).unwrap();
    }
}
