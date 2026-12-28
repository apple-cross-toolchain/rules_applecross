//! Xcode's 8-bit image of a glass composite: the chain after the GPU, replayed exactly on the solid-fill document
//! on 2026-11-27 (docs/clean-room/icon-renderer.md). The composite's RGBA16F extended-sRGB texture goes through
//! vImage to Display P3 half (a measured half-to-linear table, the exact f32 matrix with its fused multiply-add
//! order, measured encode thresholds per half code), is rounded to 16 bits by ImageIO, converted by vImage to sRGB
//! 16-bit (a measured 16-bit linearisation, the exact f32 matrix, measured encode thresholds per 16-bit code), and
//! dithered to 8 bits by vImageConvert_ARGB16UtoARGB8888_dithered with an ordered blue-noise tile of 127 x 127
//! signed offsets: out = clamp(floor((v + 128 - o) / 257), 0, 255). The tables are measured constants, shipped
//! LZFSE-compressed in `data/glass` (Logan's decision of 2026-12-06, like the rim source fields).

fn table(bytes: &[u8]) -> Vec<u8> {
    let size = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    lzfse::decode(&bytes[4..], size).expect("an output table")
}

fn f32s(raw: &[u8]) -> Vec<f32> {
    raw.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

/// The chain's tables.
pub struct Output {
    /// Linear light of each positive finite half code (0..0x7C00); negative codes mirror, non-finite give 0.
    half_linear: Vec<f32>,
    /// The least linear value encoding to each Display P3 half code 0..=0x3C00.
    half_thresholds: Vec<f32>,
    /// Linear light of each Display P3 16-bit code.
    p3_linear: Vec<f32>,
    /// The least linear value encoding to each sRGB 16-bit code.
    srgb_thresholds: Vec<f32>,
    /// The 127 x 127 ordered dither offsets.
    dither: Vec<i8>,
}

/// Extended sRGB to Display P3, linear, as vImage's f32 matrix has it.
const SRGB_TO_P3: [[f32; 3]; 3] = [[0.8224260807037354, 0.17755700647830963, 1.6891721315914765e-05], [0.0332198292016983, 0.9667982459068298, -1.806962609407492e-05], [0.01707417704164982, 0.07237478345632553, 0.9105510711669922]];
/// Display P3 to sRGB, linear, as vImage's f32 matrix has it.
const P3_TO_SRGB: [[f32; 3]; 3] = [[1.2250027656555176, -0.22497552633285522, -2.7233185392105952e-05], [-0.042092215269804, 1.042070746421814, 2.146464066754561e-05], [-0.019624916836619377, -0.07860995084047318, 1.0982348918914795]];

/// Display P3's luminance (Y of its published primaries and D65 white).
const P3_LUMINANCE: [f32; 3] = [0.22897456, 0.69173852, 0.07928691];

/// A row of a matrix applied as vImage does: the second column's product first, the others fused on in order (1, 0, 2),
/// each step rounded to f32.
fn row(r: &[f32; 3], v: [f32; 3]) -> f32 {
    let acc = (r[1] as f64 * v[1] as f64) as f32;
    let acc = (r[0] as f64 * v[0] as f64 + acc as f64) as f32;
    (r[2] as f64 * v[2] as f64 + acc as f64) as f32
}

/// The count of thresholds (after the first) not above `v`: the code `v` encodes to.
fn encode(thresholds: &[f32], v: f32) -> usize {
    thresholds[1..].partition_point(|t| *t <= v)
}

impl Output {
    pub fn load() -> Output {
        Output {
            half_linear: f32s(&table(include_bytes!("../data/glass/output-half-linear.bin"))),
            half_thresholds: f32s(&table(include_bytes!("../data/glass/output-half-thresholds.bin"))),
            p3_linear: f32s(&table(include_bytes!("../data/glass/output-p3-linear.bin"))),
            srgb_thresholds: f32s(&table(include_bytes!("../data/glass/output-srgb-thresholds.bin"))),
            dither: table(include_bytes!("../data/glass/output-dither-127.bin")).into_iter().map(|b| b as i8).collect(),
        }
    }

    /// The linear light of a half code, the value clamped to 1.0 first: the 16-bit PNG holds no more, and Visor's
    /// master (840 of 116,964 sampled pixels above 1.0 in a channel) is exact only with the clamp before the matrix.
    fn linear_of_half(&self, code: u16) -> f32 {
        let (sign, mag) = (code & 0x8000 != 0, (code & 0x7FFF) as usize);
        if mag >= 0x7C00 {
            return 0.0;
        }
        let v = self.half_linear[mag.min(0x3C00)];
        if sign { -v } else { v }
    }

    /// Stage 1 and ImageIO: an extended-sRGB half RGB pixel as Display P3 16-bit codes.
    pub fn p3_16(&self, half: [u16; 3]) -> [u16; 3] {
        let lin = [0, 1, 2].map(|k| self.linear_of_half(half[k]));
        [0, 1, 2].map(|k| {
            let l = row(&SRGB_TO_P3[k], lin);
            let code = encode(&self.half_thresholds, l.abs()) as u16;
            let h = crate::colour::half_to_f64(code) as f32 * if l < 0.0 { -1.0 } else { 1.0 };
            // ImageIO's 16-bit rounding: floor(f32(f32(h * 65535) + 0.5)), clamped
            let q = (((h * 65535.0) as f32 + 0.5) as f32).floor();
            q.clamp(0.0, 65535.0) as u16
        })
    }

    /// Stage 2: Display P3 16-bit codes as sRGB 16-bit codes.
    pub fn srgb_16(&self, p3: [u16; 3]) -> [u16; 3] {
        let lin = [0, 1, 2].map(|k| self.p3_linear[p3[k] as usize]);
        [0, 1, 2].map(|k| encode(&self.srgb_thresholds, row(&P3_TO_SRGB[k], lin)) as u16)
    }

    /// A Display P3 pixel of an image as sRGB 16-bit codes, unless a colour
    /// of it, premultiplied, is so far outside sRGB that Xcode adds a 16-bit
    /// rendition: from 103/4096 below 0 and 14/4096 above 1 on for an 8-bit
    /// image (crate::colour), a 4096th less allowed here.
    pub fn p3_to_srgb(&self, p3: [u16; 3], alpha: u16) -> Option<[u16; 3]> {
        let lin = [0, 1, 2].map(|k| self.p3_linear[p3[k] as usize]);
        let inside = |l: f32| {
            let a = l.abs() as f64;
            let e = if a <= 0.0031308 { 12.92 * a } else { 1.055 * a.powf(1.0 / 2.4) - 0.055 };
            (-101.0..=4108.0).contains(&(e.copysign(l as f64) * alpha as f64 / 65535.0 * 4096.0))
        };
        let linear = P3_TO_SRGB.map(|r| row(&r, lin));
        linear.iter().all(|&l| inside(l)).then(|| linear.map(|l| encode(&self.srgb_thresholds, l) as u16))
    }

    /// A Display P3 pixel in linear sRGB, and as 16-bit codes, clipped.
    pub fn p3_as_srgb(&self, p3: [u16; 3]) -> ([f32; 3], [u16; 3]) {
        let lin = p3.map(|v| self.p3_linear[v as usize]);
        let linear = P3_TO_SRGB.map(|r| row(&r, lin));
        (linear, linear.map(|l| encode(&self.srgb_thresholds, l) as u16))
    }

    /// The dithered 8-bit value of a 16-bit code at a pixel.
    pub fn dither_8(&self, v: u16, x: usize, y: usize) -> u8 {
        let o = self.dither[(y % 127) * 127 + x % 127] as i32;
        ((v as i32 + 128 - o).div_euclid(257)).clamp(0, 255) as u8
    }

    /// A Display P3 16-bit pixel in grey: its luminance as sRGB encodes it, as a half's code.
    pub fn grey_half(&self, p3: [u16; 3]) -> u16 {
        encode(&self.half_thresholds, row(&P3_LUMINANCE, p3.map(|v| self.p3_linear[v as usize]))) as u16
    }

    /// The 8-bit RGB of a composite's half RGB at a pixel.
    #[cfg(test)]
    pub fn rgb8(&self, half: [u16; 3], x: usize, y: usize) -> [u8; 3] {
        let s = self.srgb_16(self.p3_16(half));
        [0, 1, 2].map(|k| self.dither_8(s[k], x, y))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A grey's half is itself; one a step off grey takes its luminance (Xcode's image of a gradient, pixel for pixel).
    #[test]
    fn grey_halves() {
        let o = Output::load();
        for h in [0, 0x3000, 0x3555, 0x3800, 0x3A20, 0x3C00] {
            assert_eq!(o.grey_half(o.p3_16([h; 3])), h);
        }
        assert_eq!(o.grey_half(o.p3_16([0x3804, 0x3800, 0x3800])), 0x3801);
    }

    #[test]
    fn tables_load_and_bracket() {
        let o = Output::load();
        assert_eq!((o.half_linear.len(), o.half_thresholds.len(), o.p3_linear.len(), o.srgb_thresholds.len(), o.dither.len()), (0x7C00, 0x3C01, 65536, 65536, 127 * 127));
        assert_eq!(o.half_linear[0x3C00], 1.0);
        assert_eq!(o.p3_linear[65535], 1.0);
        // white and black pass through; a mid grey lands near its 16-bit code
        assert_eq!(o.p3_16([0x3C00; 3]), [65535; 3]);
        assert_eq!(o.srgb_16([65535; 3]), [65535; 3]);
        assert_eq!(o.p3_16([0; 3]), [0; 3]);
        let g = o.srgb_16(o.p3_16([0x3800; 3]));
        assert!(g.iter().all(|v| (*v as i32 - 32768).abs() < 200), "{g:?}");
        assert!(o.dither.iter().all(|d| (-127..=127).contains(d)));
    }

    /// Xcode's own 8-bit image of Visor's composite when `GLASS_DUMPS_VISOR` holds its captured pass039 beside
    /// `visor-ios-any.rgba` (the document's Flattened/ios_any.png as raw RGBA, written by tools/icon_flattened.py's
    /// reader): byte for byte.
    #[test]
    fn visor_master_byte_exact() {
        let Ok(dir) = std::env::var("GLASS_DUMPS_VISOR") else { return };
        let Ok(master) = std::fs::read(std::path::Path::new(&dir).join("visor-ios-any.rgba")) else { return };
        let target = std::fs::read_dir(&dir).unwrap().filter_map(Result::ok).map(|e| e.path()).find(|p| p.file_name().unwrap().to_str().unwrap().starts_with("pass039-")).unwrap();
        let target = std::fs::read(target).unwrap();
        let o = Output::load();
        let (mut n, mut bad) = (0, 0);
        for y in 0..1024 {
            for x in 0..1024 {
                let i = (y * 1024 + x) * 8;
                let h = [0, 1, 2].map(|k| u16::from_le_bytes([target[i + k * 2], target[i + k * 2 + 1]]));
                let got = o.rgb8(h, x, y);
                n += 1;
                bad += (got != [master[(y * 1024 + x) * 4], master[(y * 1024 + x) * 4 + 1], master[(y * 1024 + x) * 4 + 2]]) as usize;
            }
        }
        eprintln!("Visor master from the captured composite: {bad} of {n} pixels differ");
        assert_eq!(bad, 0);
    }
}
