//! Pixels: decoding source PNGs, resampling, and the PNGs bundles carry for
//! their icons: CgBI for devices, plain for simulators.

/// 8-bit RGBA with straight (unpremultiplied) alpha, row-major.
#[derive(Clone)]
pub struct Rgba {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}

impl Rgba {
    /// Whether Xcode stores the image as GA8: every pixel grey once
    /// premultiplied (R = G = B), whatever the PNG's colour type. A
    /// transparent red pixel in a grey image keeps it grey, as does (10, 12,
    /// 11) at alpha 1; (200, 0, 0) at alpha 1 doesn't.
    pub fn is_gray(&self) -> bool {
        self.premultiplied_bgra().chunks_exact(4).all(|p| p[0] == p[1] && p[1] == p[2])
    }

    /// Premultiplied BGRA, the byte order CoreUI's ARGB renditions and CgBI
    /// PNGs both store.
    pub fn premultiplied_bgra(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.data.len());
        for p in self.data.chunks_exact(4) {
            let a = p[3] as u32;
            let m = |c: u8| ((c as u32 * a + 127) / 255) as u8;
            out.extend_from_slice(&[m(p[2]), m(p[1]), m(p[0]), p[3]]);
        }
        out
    }

    /// The image premultiplied and back, both rounding to nearest: how
    /// Xcode writes a macOS icon family's PNGs (a fully transparent pixel's
    /// colour is lost; Flutter's macOS icons, all 81,920 pixels).
    pub fn premultiplied_round_trip(&self) -> Rgba {
        let mut data = Vec::with_capacity(self.data.len());
        for p in self.data.chunks_exact(4) {
            let a = p[3] as u32;
            let c = |c: u8| if a == 0 { 0 } else { (((c as u32 * a + 127) / 255 * 255 + a / 2) / a).min(255) as u8 };
            data.extend_from_slice(&[c(p[0]), c(p[1]), c(p[2]), p[3]]);
        }
        Rgba { width: self.width, height: self.height, data }
    }
}

/// Whether a PNG carries alpha: a colour type with it, or transparency.
pub fn png_has_alpha(bytes: &[u8]) -> bool {
    let color_type = bytes.get(25).copied().unwrap_or(0);
    let mut p = 8;
    let mut trns = false;
    while p + 8 <= bytes.len() {
        let n = u32::from_be_bytes(bytes[p..p + 4].try_into().unwrap()) as usize;
        trns |= &bytes[p + 4..p + 8] == b"tRNS";
        p += 12 + n;
    }
    color_type & 4 != 0 || trns
}

/// ICC profiles Xcode's actool leaves image set pixels unchanged under, by
/// the FNV-1a hash of the profile: sRGB IEC61966-2.1 and GIMP's built-in
/// sRGB, as found in the corpus (two and three variants), each compiled
/// with an opaque gradient against the same image without it, and grey
/// profiles with sRGB's tone curve (two variants, corpus images against
/// themselves without them).
const IDENTITY_PROFILES: [u64; 7] = [
    0x15f0_d93d_5a6c_822f,
    0x56d2_cbfc_a6b5_4318,
    0x18f3_1643_b67c_381c,
    0xb90f_aac3_c5f1_db88,
    0xbe36_3e25_afda_ca4a,
    0xeb19_7747_8678_71f2,
    0xaec0_702e_e08b_ab34,
];

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

/// Generic Gray Gamma 2.2 profiles, two variants, under which a grey PNG's
/// pixels are what they are without one.
const GREY_PROFILES: [u64; 2] = [0x9fde_a0ba_004c_3fdc, 0xaf58_4d57_de4d_8492];

/// Whether a profile changes no pixel of an image of this colour type.
fn is_identity(profile: &[u8], colour: png::ColorType) -> bool {
    let hash = fnv1a(profile);
    let grey = matches!(colour, png::ColorType::Grayscale | png::ColorType::GrayscaleAlpha);
    IDENTITY_PROFILES.contains(&hash) || grey && (GREY_PROFILES.contains(&hash) || crate::colour::is_srgb_grey(profile))
}

/// A PNG's first chunk of a kind before its pixels.
fn find_chunk<'a>(bytes: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    let mut p = 8;
    while p + 8 <= bytes.len() {
        let n = u32::from_be_bytes(bytes[p..p + 4].try_into().unwrap()) as usize;
        match &bytes[p + 4..p + 8] {
            k if k == kind => return bytes.get(p + 8..p + 8 + n),
            b"IDAT" => return None,
            _ => p = p.checked_add(12 + n)?,
        }
    }
    None
}

/// What a PNG's `gAMA` and `cHRM` say of its colours, as ImageIO takes them.
enum Gamma {
    /// sRGB's: without a `gAMA`, or with an `sRGB` chunk, whatever the others
    /// say; a `gAMA` within 10 or so of 1/2.2's, 45455; and, of a colour
    /// image without a `cHRM`, one of 2.2 itself, written the wrong way round.
    Srgb,
    /// A gamma in units of 1/100000, with Display P3's chromaticities or
    /// sRGB's.
    Other(u32, bool),
    Unknown,
}

fn gamma(bytes: &[u8]) -> Gamma {
    let words = |c: &[u8]| c.chunks_exact(4).map(|v| u32::from_be_bytes(v.try_into().unwrap())).collect::<Vec<_>>();
    let Some(gamma) = find_chunk(bytes, b"gAMA").map(words) else { return Gamma::Srgb };
    if find_chunk(bytes, b"sRGB").is_some() {
        return Gamma::Srgb;
    }
    let (Some(&gamma), chromaticities) = (gamma.first(), find_chunk(bytes, b"cHRM").map(words)) else { return Gamma::Unknown };
    let colour = bytes.get(25).is_some_and(|t| t & 2 != 0);
    let near = (45445..=45464).contains(&gamma);
    match chromaticities.as_deref() {
        // sRGB's, as they are and as Photoshop rounds them.
        None | Some([31270, 32900, 64000, 33000, 30000, 60000, 15000, 6000] | [31269, 32899, 63999, 33001, 30000, 60000, 15000, 5999]) if near => Gamma::Srgb,
        None if colour && (219998..=220002).contains(&gamma) => Gamma::Srgb,
        None | Some([31270, 32900, 64000, 33000, 30000, 60000, 15000, 6000]) => Gamma::Other(gamma, false),
        Some([31270, 32900, 68000, 32000, 26500, 69000, 15000, 6000]) => Gamma::Other(gamma, true),
        _ => Gamma::Unknown,
    }
}

/// Whether a PNG's `cHRM`, where it has one, is a display's: the white point
/// well within the triangle of red, green and blue, which go round it that
/// way. Beside some others Xcode leaves the PNG's profile out.
fn sensible_chromaticities(bytes: &[u8]) -> bool {
    let Some(chunk) = find_chunk(bytes, b"cHRM") else { return true };
    let v: Vec<f64> = chunk.chunks_exact(4).map(|v| u32::from_be_bytes(v.try_into().unwrap()) as f64 / 1e5).collect();
    let &[wx, wy, rx, ry, gx, gy, bx, by] = v.as_slice() else { return false };
    let area = |a: (f64, f64), b: (f64, f64), c: (f64, f64)| (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
    let (w, r, g, b) = ((wx, wy), (rx, ry), (gx, gy), (bx, by));
    let all = area(r, g, b);
    [w, r, g, b].iter().all(|p| p.0 > 0.0 && p.1 >= 0.01 && p.0 + p.1 <= 1.0)
        && all > 0.02
        && [area(w, r, g), area(w, g, b), area(w, b, r)].iter().all(|part| *part >= 0.05 * all)
}

/// Refuses a PNG Xcode colour-manages: an ICC profile other than the sRGB
/// ones above, or a gamma, or chromaticities beside one, other than sRGB's
/// ([`gamma`]). Xcode converts those to sRGB before encoding image sets
/// and app icons (Display, Display P3, Generic RGB, opRGB and HD 709
/// profiles, gamma 1.0, P3 primaries), which isn't established
/// (docs/clean-room/actool.md).
pub fn check_color_management(bytes: &[u8]) -> Result<(), String> {
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let reader = decoder.read_info().map_err(|e| e.to_string())?;
    let info = reader.info();
    let managed = info.icc_profile.as_ref().is_some_and(|p| !is_identity(p, info.color_type))
        || info.icc_profile.is_none() && !matches!(gamma(bytes), Gamma::Srgb);
    if managed {
        return Err("this PNG is colour-managed (an ICC profile, or a gamma or chromaticities, other than sRGB's), which Xcode converts in a way not established for this actool".into());
    }
    Ok(())
}

/// Decodes a PNG as Xcode reads an app icon's: in sRGB, converting its
/// profile's colours where that is established (crate::colour). An icon
/// Xcode would also store at 16 bits is refused.
pub fn decode_png_srgb(bytes: &[u8]) -> Result<Rgba, String> {
    match decode_png_extended(bytes)? {
        (image, None) => Ok(image),
        (_, Some(_)) => Err("this PNG has colours outside sRGB, for which Xcode adds a 16-bit extended-sRGB rendition this actool doesn't write for icons".into()),
    }
}

/// Decodes a PNG as Xcode reads an image set's: in sRGB, as
/// [`decode_png_srgb`], with the 16-bit rendition Xcode adds for colours
/// outside sRGB from a wide-gamut profile (crate::colour::Conversion), and
/// refusing other colour management as check_color_management does.
pub fn decode_png_extended(bytes: &[u8]) -> Result<(Rgba, Option<Vec<u16>>), String> {
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let reader = decoder.read_info().map_err(|e| e.to_string())?;
    let info = reader.info();
    let Some(profile) = info.icc_profile.as_ref().filter(|p| !is_identity(p, info.color_type)) else {
        let rgb = matches!(info.color_type, png::ColorType::Rgb | png::ColorType::Rgba | png::ColorType::Indexed);
        // Without a profile: beside sRGB's or a grey one a gamma isn't
        // established.
        if let (None, true, Gamma::Other(gamma, p3)) = (&info.icc_profile, rgb, gamma(bytes)) {
            check_depth(bytes, true)?;
            let conversion = crate::colour::gamma_conversion(gamma, p3).ok_or("this PNG's gamma is not supported by this actool")?;
            let mut image = decode_png(bytes)?;
            let extended = conversion.convert(&mut image.data);
            check_indexed(info, &extended)?;
            return Ok((image, extended));
        }
        check_color_management(bytes)?;
        check_depth(bytes, false)?;
        return Ok((decode_png(bytes)?, None));
    };
    // A profile is what counts, whatever a gamma and a display's
    // chromaticities beside it say; but an sRGB chunk isn't one the format
    // allows there.
    if find_chunk(bytes, b"sRGB").is_some() || !matches!(info.color_type, png::ColorType::Rgb | png::ColorType::Rgba | png::ColorType::Indexed) {
        return Err("this PNG's ICC profile with an sRGB chunk or grey pixels is not supported by this actool".into());
    }
    if !sensible_chromaticities(bytes) {
        return Err("chromaticities that aren't a display's, beside this PNG's ICC profile, are not supported by this actool".into());
    }
    check_depth(bytes, true)?;
    let conversion = crate::colour::conversion(profile)?;
    let mut image = decode_png(bytes)?;
    let extended = conversion.convert(&mut image.data);
    check_indexed(info, &extended)?;
    Ok((image, extended))
}

/// Refuses an indexed PNG with colours outside sRGB: Xcode added no 16-bit
/// rendition to an opaque one, but one to one with transparency (a probe
/// each).
fn check_indexed(info: &png::Info, extended: &Option<Vec<u16>>) -> Result<(), String> {
    if info.color_type == png::ColorType::Indexed && extended.is_some() {
        return Err("an indexed PNG with colours outside sRGB is not supported by this actool".into());
    }
    Ok(())
}

/// An image set's 16-bit colour PNG at 8 bits: its samples in sRGB at 16
/// bits, each dithered by its pixel's place, then the colours premultiplied
/// (crate::output). A grey one has a 16-bit rendition too, as has one with
/// colours outside sRGB, which this actool doesn't write.
fn decode_16_bits(bytes: &[u8]) -> Result<Rgba, String> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::IDENTITY);
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let channels = info.color_type.samples();
    if channels < 3 || reader.info().trns.is_some() {
        return Err("a 16-bit PNG that is grey or has a transparent colour is not supported by this actool".into());
    }
    let srgb = match &reader.info().icc_profile {
        Some(p) if !IDENTITY_PROFILES.contains(&fnv1a(p)) => {
            if !crate::colour::is_display_p3(p) || find_chunk(bytes, b"gAMA").is_some() {
                return Err("a 16-bit PNG with a profile other than sRGB's and Display P3's is not supported by this actool".into());
            }
            false
        }
        _ if matches!(gamma(bytes), Gamma::Srgb) => true,
        _ => return Err("a 16-bit PNG with a gamma is not supported by this actool".into()),
    };
    let output = crate::output::Output::load();
    let (width, height) = (info.width as usize, info.height as usize);
    let samples: Vec<u16> = buf[..info.buffer_size()].chunks_exact(2).map(|v| u16::from_be_bytes([v[0], v[1]])).collect();
    let mut data = Vec::with_capacity(4 * width * height);
    for (at, p) in samples.chunks_exact(channels).enumerate() {
        let (x, y) = (at % width, at / width);
        let alpha = *p.get(3).unwrap_or(&65535);
        let colour = [p[0], p[1], p[2]];
        let colour = if srgb {
            colour
        } else {
            output.p3_to_srgb(colour, alpha).ok_or("a 16-bit PNG with colours outside sRGB is not supported by this actool: Xcode adds a 16-bit rendition")?
        };
        data.extend([colour[0], colour[1], colour[2], alpha].map(|v| output.dither_8(v, x, y)));
    }
    let image = Rgba { width, height, data };
    if image.is_gray() {
        return Err("a 16-bit PNG whose pixels are all grey is not supported by this actool: Xcode adds a 16-bit rendition".into());
    }
    Ok(image)
}

/// Decodes an image set's PNG: as [`decode_png_extended`], or one of 16 bits
/// ([`decode_16_bits`]; an icon's is resampled first), or a CgBI one,
/// whose pixels are stored premultiplied, blue first, and without zlib's
/// wrapping; its flags say whether it is opaque, whatever its alpha.
pub fn decode_set_png(bytes: &[u8]) -> Result<(Rgba, Option<Vec<u16>>), String> {
    if bytes.get(12..16) != Some(b"CgBI") {
        if bytes.get(24) == Some(&16) {
            return Ok((decode_16_bits(bytes)?, None));
        }
        return decode_png_extended(bytes);
    }
    let opaque = match find_chunk(bytes, b"CgBI") {
        Some([0x50, 0, 0x20, 0x06]) => true,
        Some([0x50, 0, 0x20, 0x02]) => false,
        _ => return Err("a CgBI PNG of another kind is not supported by this actool".into()),
    };
    let (mut plain, mut data) = (bytes[..8].to_vec(), vec![0x78, 0x9c]);
    let mut p = 8;
    while p + 8 <= bytes.len() {
        let n = u32::from_be_bytes(bytes[p..p + 4].try_into().unwrap()) as usize;
        let (kind, body) = (&bytes[p + 4..p + 8], p.checked_add(8 + n).and_then(|end| bytes.get(p + 8..end)).ok_or("a CgBI PNG cut short")?);
        match kind {
            b"IHDR" if body.get(8..) != Some(&[8, 6, 0, 0, 0]) => return Err("a CgBI PNG other than 8-bit RGBA is not supported by this actool".into()),
            b"IHDR" => chunk(&mut plain, b"IHDR", body),
            b"IDAT" => data.extend_from_slice(body),
            b"iCCP" => return Err("a CgBI PNG with a profile is not supported by this actool".into()),
            _ => {}
        }
        p += 12 + n;
    }
    if !matches!(gamma(bytes), Gamma::Srgb) {
        return Err("a CgBI PNG with a gamma is not supported by this actool".into());
    }
    // The decoder doesn't check zlib's checksum.
    data.extend_from_slice(&[0; 4]);
    chunk(&mut plain, b"IDAT", &data);
    chunk(&mut plain, b"IEND", &[]);
    let mut image = decode_png(&plain)?;
    for p in image.data.chunks_exact_mut(4) {
        if opaque {
            (p[0], p[2], p[3]) = (p[2], p[0], 255);
            continue;
        }
        let a = p[3] as u32;
        if p[..3].iter().any(|&c| c as u32 > a) {
            return Err("a CgBI PNG with a colour beyond its alpha is not supported by this actool".into());
        }
        // Premultiplied again, it is what it was.
        let straight = |c: u8| (c as u32 * 255 + a / 2).checked_div(a).unwrap_or(0) as u8;
        let colour = [straight(p[2]), straight(p[1]), straight(p[0])];
        p[..3].copy_from_slice(&colour);
    }
    Ok((image, None))
}

/// Refuses a 16-bit PNG but for one that is an 8-bit colour image's: Xcode
/// adds a 16-bit rendition to a grey one, and brings finer samples (and any
/// whose profile it converts) to 8 bits neither cut nor rounded, in a way
/// not established (docs/clean-room/actool.md).
pub fn check_depth(bytes: &[u8], converted: bool) -> Result<(), String> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::IDENTITY);
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    if reader.info().bit_depth != png::BitDepth::Sixteen {
        return Ok(());
    }
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let samples = &buf[..info.buffer_size()];
    let channels = info.color_type.samples();
    let colour = channels >= 3 && samples.chunks_exact(2 * channels).any(|p| p[0] != p[2] || p[0] != p[4]);
    if converted || !colour || samples.chunks_exact(2).any(|v| v[0] != v[1]) {
        return Err("a 16-bit PNG whose samples aren't an 8-bit colour image's is not supported by this actool: Xcode brings it to 8 bits in a way not established".into());
    }
    Ok(())
}

pub fn decode_png(bytes: &[u8]) -> Result<Rgba, String> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let (w, h) = (info.width as usize, info.height as usize);
    let src = &buf[..info.buffer_size()];
    let mut data = Vec::with_capacity(w * h * 4);
    match info.color_type {
        png::ColorType::Rgba => data.extend_from_slice(src),
        png::ColorType::Rgb => src.chunks_exact(3).for_each(|p| data.extend_from_slice(&[p[0], p[1], p[2], 255])),
        png::ColorType::GrayscaleAlpha => src.chunks_exact(2).for_each(|p| data.extend_from_slice(&[p[0], p[0], p[0], p[1]])),
        png::ColorType::Grayscale => src.iter().for_each(|&g| data.extend_from_slice(&[g, g, g, 255])),
        png::ColorType::Indexed => return Err("indexed PNG left unexpanded".into()),
    }
    Ok(Rgba { width: w, height: h, data })
}

/// Premultiplied BGRA pixels, row-major.
#[derive(Clone)]
pub struct Bgra {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}

impl Rgba {
    pub fn to_bgra(&self) -> Bgra {
        Bgra { width: self.width, height: self.height, data: self.premultiplied_bgra() }
    }
}

/// CoreGraphics' high-quality resampling, as actool uses it; see
/// docs/clean-room/actool.md#resampling.
pub fn resize(src: &Bgra, dw: usize, dh: usize) -> Bgra {
    let mut out = filtered(&filtered(src, dw, false), dh, true);
    raise_opacity(&mut out);
    out
}

/// A pixel stays premultiplied: its alpha raised to its largest colour (translucent icons' faint edges: five random icons, every
/// pixel).
pub(crate) fn raise_opacity(image: &mut Bgra) {
    for p in image.data.chunks_exact_mut(4) {
        p[3] = p[3].max(p[0]).max(p[1]).max(p[2]);
    }
}

/// [`resize`] of one side: every row of `src` brought to `to` pixels, or every column (`down`).
pub(crate) fn filtered(src: &Bgra, to: usize, down: bool) -> Bgra {
    let (w, h) = if down { (src.width, to) } else { (to, src.height) };
    let taps = weights(if down { src.height } else { src.width }, to);
    let mut data = vec![0u8; w * h * 4];
    for (at, out) in data.iter_mut().enumerate() {
        let (x, y, c) = (at / 4 % w, at / 4 / w, at % 4);
        let of = |j: usize| if down { src.data[(j * w + x) * 4 + c] } else { src.data[(y * src.width + j) * 4 + c] };
        *out = round14(taps[if down { y } else { x }].iter().map(|&(j, w)| of(j) as i64 * w as i64).sum());
    }
    Bgra { width: w, height: h, data }
}

/// Whether a line of `src` pixels brought to `dst` by [`filtered`] has one with two nearest and weights that don't add up. That
/// each of the two takes half of the rest then is measured for rows: nine of nine pictures, eight of them closed when this was written.
pub(crate) fn rest_between_two(src: usize, dst: usize) -> bool {
    src != dst && reached(src, dst).any(|taps| weighed(&taps).1.is_err_and(|rest| rest != 0))
}

fn round14(acc: i64) -> u8 {
    ((acc + 8192) >> 14).clamp(0, 255) as u8
}

fn lanczos2(x: f64) -> f64 {
    if x.abs() >= 2.0 {
        return 0.0;
    }
    if x == 0.0 {
        return 1.0;
    }
    let a = std::f64::consts::PI * x;
    (a.sin() / a) * ((a / 2.0).sin() / (a / 2.0))
}

/// Per output pixel, the source's pixels in reach, which may lie beyond its edges, with their distances in output pixels. Where an
/// output pixel lies is the step added up, and the distances are added up from the first: in double precision, they decide which
/// pixel is the nearest where it lies between two (342 places of 51 sizes).
fn reached(src: usize, dst: usize) -> impl Iterator<Item = Vec<(i64, f64)>> {
    let scale = if dst > 1 && src > 1 { (dst - 1) as f64 / (src - 1) as f64 } else { 1.0 };
    let step = 1.0 / scale;
    std::iter::successors(Some(0.0), move |c| Some(c + step)).take(dst).map(move |c| {
        // Where less than a pixel is in reach, which only happens enlarging, the two around it.
        let (first, last) = ((c - 2.0 * step).ceil().min(c.floor()) as i64, (c + 2.0 * step).floor().max(c.ceil()) as i64);
        let distances = std::iter::successors(Some((first as f64 - c) * scale), |x| Some(x + scale));
        (first..=last).zip(distances).collect()
    })
}

/// The 14-bit weights of pixels [`reached`], and which one is the nearest. That one counts whole and takes what the others leave of
/// 16,384; where two are, neither counts whole, each takes half of that rest, and the rest is given.
fn weighed(taps: &[(i64, f64)]) -> (Vec<i32>, Result<usize, i32>) {
    let least = taps.iter().map(|t| t.1.abs()).fold(f64::MAX, f64::min);
    let nearest: Vec<usize> = (0..taps.len()).filter(|&i| taps[i].1.abs() == least).collect();
    let weight = |i: usize| if nearest == [i] { 1.0 } else { lanczos2(taps[i].1) };
    let total: f64 = (0..taps.len()).map(weight).sum();
    let mut weights: Vec<i32> = (0..taps.len()).map(|i| (weight(i) / total * 16384.0).round() as i32).collect();
    let rest = 16384 - weights.iter().sum::<i32>();
    weights[nearest[0]] += rest - rest / 2;
    weights[nearest[nearest.len() - 1]] += rest / 2;
    (weights, if nearest.len() == 1 { Ok(nearest[0]) } else { Err(rest) })
}

/// Per output pixel, (source index, 14-bit weight) pairs. The weights are rounded before one beyond an edge is added to the edge
/// pixel's.
fn weights(src: usize, dst: usize) -> Vec<Vec<(usize, i32)>> {
    if src == dst {
        return (0..dst).map(|i| vec![(i, 16384)]).collect();
    }
    let line = |taps: Vec<(i64, f64)>| {
        let mut out: Vec<(usize, i32)> = Vec::new();
        for (&(j, _), w) in taps.iter().zip(weighed(&taps).0) {
            let j = j.clamp(0, src as i64 - 1) as usize;
            match out.iter_mut().find(|t| t.0 == j) {
                Some(t) => t.1 += w,
                None => out.push((j, w)),
            }
        }
        out
    };
    reached(src, dst).map(line).collect()
}

// ---------------------------------------------------------------- PNG

type CInt = std::ffi::c_int;

extern "C" {
    fn deflate_parts(level: CInt, window_bits: CInt, mem_level: CInt, strategy: CInt, parts: *const *const u8, sizes: *const usize, n: CInt, out: *mut u8, out_cap: usize, out_sizes: *mut usize) -> std::ffi::c_long;
}

/// zlib settings: level, window bits (negative for raw deflate), memLevel,
/// strategy.
type Zlib = (CInt, CInt, CInt, CInt);
/// CgBI PNGs: raw deflate, level 9, memLevel 9, Z_FILTERED.
const CGBI_ZLIB: Zlib = (9, -15, 9, 1);
/// Plain PNGs: level 1, memLevel 8.
const PLAIN_ZLIB: Zlib = (1, 15, 8, 0);

// Linked so the shim resolves zlib from the same static build.
use libz_sys as _;

/// One deflate stream over `parts`, a full flush after each but the last
/// (which finishes the stream); returns the bytes of each part.
fn deflate_split(zlib: Zlib, parts: &[&[u8]]) -> Vec<Vec<u8>> {
    let ptrs: Vec<*const u8> = parts.iter().map(|p| p.as_ptr()).collect();
    let sizes: Vec<usize> = parts.iter().map(|p| p.len()).collect();
    let cap = parts.iter().map(|p| p.len() + p.len() / 1000 + 64).sum::<usize>() + 64;
    let mut out = vec![0u8; cap];
    let mut out_sizes = vec![0usize; parts.len()];
    let (level, window, mem, strategy) = zlib;
    let n = unsafe { deflate_parts(level, window, mem, strategy, ptrs.as_ptr(), sizes.as_ptr(), parts.len() as CInt, out.as_mut_ptr(), cap, out_sizes.as_mut_ptr()) };
    assert!(n >= 0, "deflate failed");
    let mut res = Vec::new();
    let mut o = 0;
    for s in out_sizes {
        res.push(out[o..o + s].to_vec());
        o += s;
    }
    res
}

/// A zlib stream of `data` at level 1 (memLevel 8), as CoreGraphics writes a
/// PDF's streams.
pub fn zlib_level_1(data: &[u8]) -> Vec<u8> {
    deflate_split(PLAIN_ZLIB, &[data]).remove(0)
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

#[cfg(test)]
pub fn crc32_of(data: &[u8]) -> u32 {
    crc32(data)
}

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xffff_ffffu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xedb8_8320 } else { c >> 1 };
        }
    }
    !c
}

/// An Apple-optimized ("CgBI") PNG: premultiplied BGRA, unfiltered rows,
/// raw deflate split into two IDAT chunks at the iDOT boundary, and the
/// colour and EXIF chunks ImageIO writes.
pub fn cgbi_png(img: &Bgra) -> Vec<u8> {
    let (w, h) = (img.width as u32, img.height as u32);
    let bgra = &img.data;
    let stride = img.width * 4;
    let first_rows = img.height / 2 + img.height % 2;
    let mut raw = Vec::with_capacity((stride + 1) * img.height);
    for y in 0..img.height {
        raw.push(0);
        raw.extend_from_slice(&bgra[y * stride..(y + 1) * stride]);
    }
    let split = first_rows * (stride + 1);
    let parts = deflate_split(CGBI_ZLIB, &[&raw[..split], &raw[split..]]);

    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    // Its alpha is to be read unless every pixel is opaque, as drawn (15
    // icons).
    let opaque = bgra.chunks_exact(4).all(|p| p[3] == 255);
    chunk(&mut out, b"CgBI", &(if opaque { 0x5000_2006u32 } else { 0x5000_2002 }).to_be_bytes());
    chunk(&mut out, b"IHDR", &ihdr(w, h));
    chunk(&mut out, b"gAMA", &45455u32.to_be_bytes());
    chunk(&mut out, b"sRGB", &[0]);
    let mut chrm = Vec::new();
    for v in [31270u32, 32900, 64000, 33000, 30000, 60000, 15000, 6000] {
        chrm.extend_from_slice(&v.to_be_bytes());
    }
    chunk(&mut out, b"cHRM", &chrm);
    chunk(&mut out, b"eXIf", &exif(w, h, true));
    // iDOT: two segments; the first's row count and IDAT offset (from the
    // iDOT chunk's start), then the second's.
    let idot_start = out.len();
    let first_idat_offset = 12 + 28; // iDOT chunk length
    let second_idat_offset = first_idat_offset + 12 + parts[0].len();
    let mut idot = Vec::new();
    for v in [2u32, 0, first_rows as u32, first_idat_offset as u32, (img.height - first_rows) as u32, first_rows as u32, second_idat_offset as u32] {
        idot.extend_from_slice(&v.to_be_bytes());
    }
    chunk(&mut out, b"iDOT", &idot);
    debug_assert_eq!(out.len() - idot_start, first_idat_offset);
    chunk(&mut out, b"IDAT", &parts[0]);
    chunk(&mut out, b"IDAT", &parts[1]);
    chunk(&mut out, b"IEND", &[]);
    out
}

fn ihdr(w: u32, h: u32) -> Vec<u8> {
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    ihdr
}

/// Rows filtered as libpng's adaptive heuristic chooses: per row, the
/// filter whose output has the least sum of absolute (signed) values, the
/// lower-numbered on a tie.
fn filter_rows(data: &[u8], width: usize, height: usize) -> Vec<u8> {
    let stride = width * 4;
    let mut out = Vec::with_capacity((stride + 1) * height);
    let zero = vec![0u8; stride];
    let mut candidate = vec![0u8; stride];
    let mut best = vec![0u8; stride];
    for y in 0..height {
        let line = &data[y * stride..(y + 1) * stride];
        let prev = if y == 0 { &zero[..] } else { &data[(y - 1) * stride..y * stride] };
        let mut best_filter = 0;
        let mut best_sum = u64::MAX;
        for f in 0..5u8 {
            for i in 0..stride {
                let a = if i >= 4 { line[i - 4] } else { 0 } as i32;
                let b = prev[i] as i32;
                let c = if i >= 4 { prev[i - 4] } else { 0 } as i32;
                let predictor = match f {
                    0 => 0,
                    1 => a,
                    2 => b,
                    3 => (a + b) / 2,
                    _ => {
                        let p = a + b - c;
                        let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
                        if pa <= pb && pa <= pc { a } else if pb <= pc { b } else { c }
                    }
                };
                candidate[i] = (line[i] as i32 - predictor) as u8;
            }
            let sum: u64 = candidate.iter().map(|&v| if v < 128 { v as u64 } else { 256 - v as u64 }).sum();
            if sum < best_sum {
                best_sum = sum;
                best_filter = f;
                best.copy_from_slice(&candidate);
            }
        }
        out.push(best_filter);
        out.extend_from_slice(&best);
    }
    out
}

/// A PNG as Xcode's actool writes one through ImageIO: straight RGBA, sRGB,
/// an EXIF chunk (with ColorSpace for images it drew), adaptively filtered
/// rows, zlib level 1, IDAT chunks of 16 KiB. As libpng does, data of 16 KiB
/// or less is compressed with the smallest window that covers it.
pub fn plain_png(img: &Rgba, exif_color_space: bool) -> Vec<u8> {
    let (w, h) = (img.width as u32, img.height as u32);
    let filtered = filter_rows(&img.data, img.width, img.height);
    let mut window: CInt = 15;
    if filtered.len() <= 16384 {
        let mut half = 1usize << (window - 1);
        while filtered.len() + 262 <= half {
            half >>= 1;
            window -= 1;
        }
    }
    let (level, _, mem, strategy) = PLAIN_ZLIB;
    let stream = deflate_split((level, window.max(9), mem, strategy), &[&filtered]).remove(0);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut out, b"IHDR", &ihdr(w, h));
    chunk(&mut out, b"sRGB", &[0]);
    chunk(&mut out, b"eXIf", &exif(w, h, exif_color_space));
    for part in stream.chunks(16384) {
        chunk(&mut out, b"IDAT", part);
    }
    chunk(&mut out, b"IEND", &[]);
    out
}

/// The icon family run-length coding of one channel: a run of three to 130
/// equal bytes is 0x80 + length - 3 and the byte; others go in literals of
/// up to 128, as length - 1 and the bytes.
fn icns_rle(plane: &[u8], out: &mut Vec<u8>) {
    let mut literal: Vec<u8> = Vec::new();
    let flush = |literal: &mut Vec<u8>, out: &mut Vec<u8>| {
        for chunk in literal.chunks(128) {
            out.push(chunk.len() as u8 - 1);
            out.extend_from_slice(chunk);
        }
        literal.clear();
    };
    let mut i = 0;
    while i < plane.len() {
        let mut j = i;
        while j < plane.len() && plane[j] == plane[i] && j - i < 130 {
            j += 1;
        }
        if j - i >= 3 {
            flush(&mut literal, out);
            out.push((0x80 + (j - i) - 3) as u8);
            out.push(plane[i]);
            i = j;
        } else {
            literal.push(plane[i]);
            i += 1;
            if literal.len() == 128 {
                flush(&mut literal, out);
            }
        }
    }
    flush(&mut literal, out);
}

/// An icon family's `ARGB` image: straight A, R, G and B planes, each run-
/// length coded, cut off at the size of the pixels themselves: an image
/// without runs loses the end of its blue (22 of 97 random icons, and 48 made
/// around the limit).
pub fn icns_argb(img: &Rgba) -> Vec<u8> {
    let mut out = b"ARGB".to_vec();
    for c in [3, 0, 1, 2] {
        let plane: Vec<u8> = img.data.chunks_exact(4).map(|p| p[c]).collect();
        icns_rle(&plane, &mut out);
    }
    out.truncate(4 + img.data.len());
    out
}

/// An icon family (`.icns`) of (type, data) entries, in order.
pub fn icns(entries: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let total = 8 + entries.iter().map(|e| 8 + e.1.len()).sum::<usize>();
    let mut out = b"icns".to_vec();
    out.extend_from_slice(&(total as u32).to_be_bytes());
    for (kind, data) in entries {
        out.extend_from_slice(*kind);
        out.extend_from_slice(&((8 + data.len()) as u32).to_be_bytes());
        out.extend_from_slice(data);
    }
    out
}

impl Bgra {
    /// Straight RGBA, for opaque images only: unpremultiplying anything else
    /// would need rounding rules not established.
    /// Straight RGBA, rounding to nearest.
    pub fn unpremultiplied_rgba(&self) -> Rgba {
        let mut data = Vec::with_capacity(self.data.len());
        for p in self.data.chunks_exact(4) {
            let a = p[3] as u32;
            let c = |c: u8| if a == 0 { 0 } else { ((c as u32 * 255 + a / 2) / a).min(255) as u8 };
            data.extend_from_slice(&[c(p[2]), c(p[1]), c(p[0]), p[3]]);
        }
        Rgba { width: self.width, height: self.height, data }
    }

    pub fn opaque_rgba(&self) -> Option<Rgba> {
        let mut data = Vec::with_capacity(self.data.len());
        for p in self.data.chunks_exact(4) {
            if p[3] != 255 {
                return None;
            }
            data.extend_from_slice(&[p[2], p[1], p[0], 255]);
        }
        Some(Rgba { width: self.width, height: self.height, data })
    }
}

/// Big-endian TIFF with one Exif IFD: ColorSpace 1 (sRGB) when asked for,
/// and the pixel dimensions.
fn exif(w: u32, h: u32, color_space: bool) -> Vec<u8> {
    let mut e = Vec::new();
    e.extend_from_slice(b"MM\x00\x2a");
    e.extend_from_slice(&8u32.to_be_bytes());
    // IFD0: one entry, ExifIFDPointer -> 26.
    e.extend_from_slice(&1u16.to_be_bytes());
    e.extend_from_slice(&[0x87, 0x69, 0x00, 0x04]);
    e.extend_from_slice(&1u32.to_be_bytes());
    e.extend_from_slice(&26u32.to_be_bytes());
    e.extend_from_slice(&0u32.to_be_bytes());
    e.extend_from_slice(&(if color_space { 3u16 } else { 2u16 }).to_be_bytes());
    if color_space {
        e.extend_from_slice(&[0xa0, 0x01, 0x00, 0x03]);
        e.extend_from_slice(&1u32.to_be_bytes());
        e.extend_from_slice(&[0x00, 0x01, 0x00, 0x00]);
    }
    e.extend_from_slice(&[0xa0, 0x02, 0x00, 0x04]);
    e.extend_from_slice(&1u32.to_be_bytes());
    e.extend_from_slice(&w.to_be_bytes());
    e.extend_from_slice(&[0xa0, 0x03, 0x00, 0x04]);
    e.extend_from_slice(&1u32.to_be_bytes());
    e.extend_from_slice(&h.to_be_bytes());
    e.extend_from_slice(&0u32.to_be_bytes());
    e
}

#[cfg(test)]
mod depth_tests {
    fn png16(color: png::ColorType, samples: &[u16]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, 1, 1);
        encoder.set_color(color);
        encoder.set_depth(png::BitDepth::Sixteen);
        let bytes: Vec<u8> = samples.iter().flat_map(|v| v.to_be_bytes()).collect();
        encoder.write_header().unwrap().write_image_data(&bytes).unwrap();
        out
    }

    /// Those Xcode was seen to compile as the 8-bit image, and those not.
    #[test]
    fn sixteen_bit_images() {
        let colour = png16(png::ColorType::Rgb, &[0x0101, 0x2020, 0xffff]);
        assert!(super::check_depth(&colour, false).is_ok());
        assert!(super::check_depth(&colour, true).is_err());
        assert!(super::check_depth(&png16(png::ColorType::Rgb, &[0x0102, 0x2020, 0xffff]), false).is_err());
        assert!(super::check_depth(&png16(png::ColorType::Rgb, &[0x2020; 3]), false).is_err());
        assert!(super::check_depth(&png16(png::ColorType::Grayscale, &[0x2020]), false).is_err());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lines exactly between two of the source's, as Xcode's pictures have them: one of the two counts whole, or, where both are as
    /// far in double precision, neither does. The sizes, the line, and which.
    #[test]
    fn lines_between_two() {
        let (first, second, neither) = (Some(0), Some(1), None);
        for (src, dst, line, want) in [
            (511, 341, 1, first),
            (1388, 1023, 7, second),
            (1388, 1023, 63, first),
            (260, 183, 13, first),
            (300, 127, 63, second),
            (200, 129, 64, second),
            (316, 87, 43, second),
            (446, 131, 39, first),
            (446, 131, 65, second),
            (446, 131, 91, second),
            (453, 129, 16, neither),
            (453, 129, 112, neither),
            (200, 65, 32, first),
            (280, 85, 42, first),
            (280, 85, 70, second),
            (454, 129, 64, first),
            (138, 73, 36, first),
            (350, 229, 114, neither),
            (208, 193, 160, first),
        ] {
            let taps = reached(src, dst).nth(line).unwrap();
            let before = (line * (src - 1) / (dst - 1)) as i64;
            assert_eq!(weighed(&taps).1.ok().map(|i| taps[i].0 - before), want, "{src} to {dst}, line {line}");
        }
    }

    /// 292 rows brought to 75: each of two nearest takes half of the 4 that the weights of row 37 leave.
    #[test]
    fn rest_of_two_nearest() {
        let side = [-10, -141, -329, -273, 352, 1583, 3018, 3992];
        let want: Vec<_> = side.iter().chain(side.iter().rev()).copied().zip(138..).map(|(w, j)| (j, w)).collect();
        assert_eq!(weights(292, 75)[37], want);
    }

    /// An image resized to its own size stays as it is, pixel for pixel: one tap of full weight each way.
    #[test]
    fn resized_to_its_own_size() {
        for size in [16, 100, 1024] {
            let mut n = 7u32;
            let mut byte = |most: u8| {
                n = n.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                ((n >> 16) % (most as u32 + 1)) as u8
            };
            let mut data = Vec::new();
            for _ in 0..size * size {
                let a = byte(255);
                data.extend([byte(a), byte(a), byte(a), a]);
            }
            let image = Bgra { width: size, height: size, data };
            assert!(resize(&image, size, size).data == image.data, "{size}");
        }
    }
}
