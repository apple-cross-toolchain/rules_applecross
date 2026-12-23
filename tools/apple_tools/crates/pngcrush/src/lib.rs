//! Xcode's `pngcrush -iphone -f 0`: a PNG as an iOS bundle has it, byte for
//! byte (docs/clean-room/pngcrush.md). copypng's bundle PNGs, and a device
//! build's app icons of an image per size (actool).

const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

/// The colour chunks libpng writes before a palette, in its order.
const BEFORE_PLTE: [&[u8; 4]; 5] = [b"gAMA", b"sRGB", b"iCCP", b"sBIT", b"cHRM"];
/// Those it writes after.
const AFTER_PLTE: [&[u8; 4]; 5] = [b"tRNS", b"bKGD", b"oFFs", b"pHYs", b"tIME"];
/// Removed: chunks Xcode's libpng doesn't know that aren't safe to copy, and
/// a palette's histogram, which it reads before it has the palette's size.
const DROPPED: [&[u8; 4]; 3] = [b"iDOT", b"cICP", b"hIST"];
/// Text, which `-rem text` removes.
const TEXT: [&[u8; 4]; 3] = [b"tEXt", b"zTXt", b"iTXt"];

/// sRGB's gamma and chromaticities, which Xcode writes beside an sRGB chunk
/// in place of any given.
const SRGB_GAMMA: u32 = 45455;
const SRGB_CHROMATICITIES: [u32; 8] = [31270, 32900, 64000, 33000, 30000, 60000, 15000, 6000];

/// Images of this many pixels or more, two rows high or more, are split in
/// two for parallel decoding (an iDOT chunk).
const SPLIT_PIXELS: u64 = 4096;

struct Chunk<'a> {
    kind: [u8; 4],
    data: &'a [u8],
}

fn chunks(data: &[u8]) -> Result<Vec<Chunk<'_>>, String> {
    if !data.starts_with(SIGNATURE) {
        return Err("not a PNG".into());
    }
    let mut out = Vec::new();
    let mut p = SIGNATURE.len();
    while p < data.len() {
        let header = data.get(p..p + 8).ok_or("a truncated chunk")?;
        let n = u32::from_be_bytes(header[..4].try_into().unwrap()) as usize;
        let kind: [u8; 4] = header[4..8].try_into().unwrap();
        let body = data.get(p + 8..p + 8 + n).ok_or("a truncated chunk")?;
        let crc = data.get(p + 8 + n..p + 12 + n).ok_or("a truncated chunk")?;
        if crc != crc32(&data[p + 4..p + 8 + n]).to_be_bytes() {
            return Err(format!("a damaged {} chunk", String::from_utf8_lossy(&kind)));
        }
        out.push(Chunk { kind, data: body });
        p += 12 + n;
        if &kind == b"IEND" {
            break;
        }
    }
    Ok(out)
}

/// What becomes of an image's text chunks: removed (`-rem text`, copypng's),
/// or kept (actool's bundle icons, converted without it).
#[derive(Clone, Copy, PartialEq)]
pub enum Text {
    Removed,
    Kept,
}

/// The PNG Xcode's `pngcrush -iphone -f 0` writes for `data`, or why this
/// one isn't established. An 8-bit RGB or RGBA image becomes an
/// Apple-optimized ("CgBI") one; an 8-bit palette or grey image keeps its
/// format, compressed anew; one of another bit depth is copied as it is.
pub fn iphone(data: &[u8], text: Text) -> Result<Vec<u8>, String> {
    let all = chunks(data)?;
    let ihdr = all.first().filter(|c| &c.kind == b"IHDR" && c.data.len() == 13).ok_or("no IHDR chunk first")?;
    if !all.iter().any(|c| &c.kind == b"IDAT") || all.last().is_none_or(|c| &c.kind != b"IEND") {
        return Err("no image data, or no end".into());
    }
    let size = |at: usize| u32::from_be_bytes(ihdr.data[at..at + 4].try_into().unwrap()) as usize;
    let (w, h) = (size(0), size(4));
    let (bit_depth, color_type, interlace) = (ihdr.data[8], ihdr.data[9], ihdr.data[12]);
    if w == 0 || h == 0 || w > 1_000_000 || h > 1_000_000 || !matches!(color_type, 0 | 2 | 3 | 4 | 6) || interlace > 1 {
        return Err(format!("an invalid header ({w}x{h}, colour type {color_type}, interlace {interlace})"));
    }
    if bit_depth != 8 {
        return Ok(data.to_vec());
    }
    let rgb = matches!(color_type, 2 | 6);

    // The ancillary chunks: each kind once, before the image data but for
    // text and the time.
    let mut kept: Vec<([u8; 4], Vec<u8>)> = Vec::new();
    // Those unknown to Xcode's libpng but safe to copy (iTXt is one), before
    // the palette and after.
    let mut unknown: [Vec<([u8; 4], &[u8])>; 2] = Default::default();
    let mut texts: [Vec<&[u8]>; 2] = Default::default();
    let mut late_time = None;
    let mut palette: Option<&[u8]> = None;
    let mut after_data = false;
    for c in &all[1..] {
        let name = String::from_utf8_lossy(&c.kind).into_owned();
        match &c.kind {
            b"IDAT" => after_data = true,
            b"IEND" => {}
            k if DROPPED.contains(&k) => {}
            k if TEXT.contains(&k) && text == Text::Removed => {}
            b"tEXt" => texts[after_data as usize].push(c.data),
            b"tIME" if after_data && late_time.is_none() && !kept.iter().any(|(n, _)| n == b"tIME") => late_time = Some(c.data),
            _ if after_data => return Err(format!("a {name} chunk after the image data is not supported by this pngcrush")),
            b"eXIf" | b"iTXt" => unknown[palette.is_some() as usize].push((c.kind, c.data)),
            b"PLTE" => {
                if palette.is_some() || !matches!(color_type, 2 | 3) || c.data.is_empty() || c.data.len() % 3 != 0 || c.data.len() > 768 {
                    return Err("this image's PLTE chunk is not supported by this pngcrush".into());
                }
                palette = Some(c.data);
            }
            k if BEFORE_PLTE.contains(&k) || AFTER_PLTE.contains(&k) => {
                if kept.iter().any(|(n, _)| n == k) {
                    return Err(format!("two {name} chunks are not supported by this pngcrush"));
                }
                let needs_palette = color_type == 3 && (k == b"tRNS" || k == b"bKGD");
                if if palette.is_some() { BEFORE_PLTE.contains(&k) } else { needs_palette } {
                    return Err(format!("a {name} chunk on the wrong side of the palette is not supported by this pngcrush"));
                }
                if k == b"sBIT" && color_type == 2 {
                    return Err("an RGB image's sBIT chunk is not supported by this pngcrush".into());
                }
                let entries = palette.map_or(0, |p| p.len() / 3);
                if k == b"tRNS" && !match color_type {
                    0 => c.data.len() == 2,
                    2 => c.data.len() == 6,
                    3 => !c.data.is_empty() && c.data.len() <= entries,
                    _ => false,
                } {
                    return Err("this image's tRNS chunk is not supported by this pngcrush".into());
                }
                // Xcode's libpng drops chromaticities out of range: refused.
                if k == b"cHRM" && !plausible_chromaticities(c.data) {
                    return Err("a cHRM chunk Xcode's libpng would ignore is not supported by this pngcrush".into());
                }
                kept.push((*k, c.data.to_vec()));
            }
            _ => return Err(format!("the {name} chunk is not supported by this pngcrush")),
        }
    }
    if color_type == 3 && palette.is_none() {
        return Err("a palette image without a palette".into());
    }
    if !texts[0].is_empty() && !unknown[1].is_empty() {
        return Err("text beside a chunk after the palette that is copied is not supported by this pngcrush".into());
    }
    if kept.iter().any(|(k, _)| k == b"sRGB") {
        kept.retain(|(k, _)| k != b"gAMA" && k != b"cHRM");
        kept.push((*b"gAMA", SRGB_GAMMA.to_be_bytes().to_vec()));
        kept.push((*b"cHRM", SRGB_CHROMATICITIES.iter().flat_map(|v| v.to_be_bytes()).collect()));
    }
    if let Some((_, icc)) = kept.iter_mut().find(|(k, _)| k == b"iCCP") {
        *icc = profile(icc, rgb)?;
    }
    let mut transparent: Option<[u8; 3]> = None;
    if color_type == 2 {
        // A transparent colour's pixels are cleared, and it goes.
        if let Some(i) = kept.iter().position(|(k, _)| k == b"tRNS") {
            let (_, d) = kept.remove(i);
            if d[0] == 0 && d[2] == 0 && d[4] == 0 {
                transparent = Some([d[1], d[3], d[5]]);
            }
        }
    } else if let Some((_, alphas)) = kept.iter_mut().find(|(k, _)| k == b"tRNS" && color_type == 3) {
        // Entries are opaque unless given.
        alphas.truncate(alphas.iter().rposition(|&a| a != 255).map_or(0, |i| i + 1));
    }
    kept.retain(|(k, d)| k != b"tRNS" || !d.is_empty());

    let bpp = match color_type {
        2 => 3,
        4 => 2,
        6 => 4,
        _ => 1,
    };
    let passes = passes(w, h, interlace == 1);
    let pixels = unfiltered(&all, &passes, bpp)?;
    let opaque = match color_type {
        4 | 6 => pixels.chunks_exact(bpp).all(|p| p[bpp - 1] == 255),
        _ => true,
    };

    // Unfiltered rows: of premultiplied BGRA, rounded to nearest, for a
    // colour image; of grey alone for an opaque one with alpha.
    let (out_bpp, out_type) = match color_type {
        2 | 6 => (4, 6),
        4 if opaque => (1, 0),
        t => (bpp, t),
    };
    let mut rows = Vec::with_capacity(pixels.len() / bpp * out_bpp + 2 * h);
    let mut at = 0;
    for &(pw, ph) in &passes {
        for _ in 0..ph {
            let row = &pixels[at..at + pw * bpp];
            at += row.len();
            rows.push(0);
            if rgb {
                for p in row.chunks_exact(bpp) {
                    if transparent.is_some_and(|t| p == t) {
                        rows.extend_from_slice(&[0; 4]);
                        continue;
                    }
                    let a = if bpp == 4 { p[3] } else { 255 } as u32;
                    let m = |c: u8| ((c as u32 * a + 127) / 255) as u8;
                    rows.extend_from_slice(&[m(p[2]), m(p[1]), m(p[0]), a as u8]);
                }
            } else {
                rows.extend(row.chunks_exact(bpp).flat_map(|p| &p[..out_bpp]));
            }
        }
    }
    if color_type == 4 && opaque {
        if let Some((_, bits)) = kept.iter_mut().find(|(k, _)| k == b"sBIT") {
            bits.truncate(1);
        }
    }

    let mut out = SIGNATURE.to_vec();
    if rgb {
        chunk(&mut out, b"CgBI", &(if opaque { 0x5000_2006u32 } else { 0x5000_2002 }).to_be_bytes());
    }
    let mut header = ihdr.data.to_vec();
    header[9] = out_type;
    chunk(&mut out, b"IHDR", &header);
    let write = |out: &mut Vec<u8>, kinds: &[&[u8; 4]]| {
        for k in kinds {
            if let Some((_, d)) = kept.iter().find(|(n, _)| n == *k) {
                chunk(out, k, d);
            }
        }
    };
    write(&mut out, &BEFORE_PLTE);
    for (k, d) in &unknown[0] {
        chunk(&mut out, k, d);
    }
    if let Some(p) = palette {
        chunk(&mut out, b"PLTE", p);
    }
    write(&mut out, &AFTER_PLTE);
    for t in &texts[0] {
        chunk(&mut out, b"tEXt", t);
    }
    for (k, d) in &unknown[1] {
        chunk(&mut out, k, d);
    }
    // A CgBI image's stream is raw, another's zlib's with the least window
    // its header can give.
    let compress = |parts: &[&[u8]]| -> Result<Vec<Vec<u8>>, String> {
        let mut parts = deflate(parts, rgb)?;
        if !rgb {
            least_window(&mut parts[0], rows.len());
        }
        Ok(parts)
    };
    if (w * h) as u64 >= SPLIT_PIXELS && h >= 2 && interlace == 0 {
        // The first part takes the odd row.
        let first = h.div_ceil(2);
        let at = first * (1 + out_bpp * w);
        let parts = compress(&[&rows[..at], &rows[at..]])?;
        // Each part's first row, rows and offset from the iDOT chunk's start
        // to its IDAT chunk's.
        let idot_size = 12 + 28;
        let idot = [2, 0, first, idot_size, first, h - first, idot_size + 12 + parts[0].len()];
        chunk(&mut out, b"iDOT", &idot.iter().flat_map(|v| (*v as u32).to_be_bytes()).collect::<Vec<u8>>());
        for p in &parts {
            chunk(&mut out, b"IDAT", p);
        }
    } else {
        chunk(&mut out, b"IDAT", &compress(&[&rows])?.remove(0));
    }
    if let Some(t) = late_time {
        chunk(&mut out, b"tIME", t);
    }
    for t in &texts[1] {
        chunk(&mut out, b"tEXt", t);
    }
    chunk(&mut out, b"IEND", &[]);
    Ok(out)
}

/// The image's passes, each its width and height: one, or Adam7's that have
/// pixels.
fn passes(w: usize, h: usize, interlaced: bool) -> Vec<(usize, usize)> {
    if !interlaced {
        return vec![(w, h)];
    }
    [(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)]
        .iter()
        .map(|&(x, y, dx, dy)| (w.saturating_sub(x).div_ceil(dx), h.saturating_sub(y).div_ceil(dy)))
        .filter(|&(pw, ph)| pw > 0 && ph > 0)
        .collect()
}

/// The image data's bytes, without the rows' filters: `passes`' rows, one
/// after another.
fn unfiltered(all: &[Chunk], passes: &[(usize, usize)], bpp: usize) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let compressed: Vec<u8> = all.iter().filter(|c| &c.kind == b"IDAT").flat_map(|c| c.data).copied().collect();
    let size: usize = passes.iter().map(|&(w, h)| (1 + w * bpp) * h).sum();
    let mut raw = Vec::new();
    // One byte more shows data past the image's.
    flate2::read::ZlibDecoder::new(&compressed[..]).take(size as u64 + 1).read_to_end(&mut raw).map_err(|e| format!("the image data: {e}"))?;
    if raw.len() != size {
        return Err("image data of another size than the image's".into());
    }
    let mut out: Vec<u8> = Vec::with_capacity(size);
    let mut at = 0;
    for &(w, h) in passes {
        let stride = w * bpp;
        let start = out.len();
        for y in 0..h {
            let (filter, row) = (raw[at], &raw[at + 1..at + 1 + stride]);
            at += 1 + stride;
            for (x, &v) in row.iter().enumerate() {
                let n = out.len();
                let a = if x >= bpp { out[n - bpp] } else { 0 };
                let b = if y > 0 { out[n - stride] } else { 0 };
                let c = if x >= bpp && y > 0 { out[n - stride - bpp] } else { 0 };
                let predicted = match filter {
                    0 => 0,
                    1 => a,
                    2 => b,
                    3 => ((a as u16 + b as u16) / 2) as u8,
                    4 => {
                        let p = a as i32 + b as i32 - c as i32;
                        let (pa, pb, pc) = ((p - a as i32).abs(), (p - b as i32).abs(), (p - c as i32).abs());
                        if pa <= pb && pa <= pc {
                            a
                        } else if pb <= pc {
                            b
                        } else {
                            c
                        }
                    }
                    f => return Err(format!("an unknown row filter {f}")),
                };
                out.push(v.wrapping_add(predicted));
            }
        }
        debug_assert_eq!(out.len() - start, stride * h);
    }
    Ok(out)
}

/// Gives a zlib stream's header the least window that holds `size` bytes, as
/// libpng does, whatever window it was compressed with.
fn least_window(stream: &mut [u8], size: usize) {
    let bits = (8..15).find(|b| 1usize << b >= size).unwrap_or(15);
    let method = (((bits - 8) << 4) | 8) as u8;
    let level = stream[1] & 0xe0;
    let check = 31 - (method as u16 * 256 + level as u16) % 31;
    stream[0] = method;
    stream[1] = level + (check % 31) as u8;
}

/// An iCCP chunk's profile, deflated again: raw for a CgBI image, as its
/// image data is.
fn profile(icc: &[u8], raw: bool) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let name = icc.iter().position(|&b| b == 0).ok_or("an iCCP chunk without a name")?;
    if icc.get(name + 1) != Some(&0) {
        return Err("an iCCP chunk of another compression method is not supported by this pngcrush".into());
    }
    let mut profile = Vec::new();
    flate2::read::ZlibDecoder::new(&icc[name + 2..]).read_to_end(&mut profile).map_err(|e| format!("an iCCP profile: {e}"))?;
    // A profile whose header gives another length Xcode's libpng drops:
    // refused.
    if profile.len() < 4 || u32::from_be_bytes(profile[..4].try_into().unwrap()) as usize != profile.len() {
        return Err("an iCCP profile Xcode's libpng would ignore (its length isn't its header's) is not supported by this pngcrush".into());
    }
    let mut out = icc[..name + 2].to_vec();
    out.extend(deflate(&[&profile], raw)?.remove(0));
    Ok(out)
}

/// Whether a cHRM chunk's white point and primaries are each an x and y of
/// at most 1 together, with a positive white y.
fn plausible_chromaticities(data: &[u8]) -> bool {
    if data.len() != 32 {
        return false;
    }
    let v: Vec<u32> = data.chunks_exact(4).map(|b| u32::from_be_bytes(b.try_into().unwrap())).collect();
    v.iter().all(|&x| x <= i32::MAX as u32) && v[1] > 0 && v.chunks_exact(2).all(|p| p[0] as u64 + p[1] as u64 <= 100_000)
}

/// One deflate stream over `parts` (zlib's level 9, memLevel 9, Z_FILTERED),
/// raw or with zlib's header and checksum, each but the last ending in a full flush: the bytes of each.
fn deflate(parts: &[&[u8]], raw: bool) -> Result<Vec<Vec<u8>>, String> {
    use libz_sys as z;
    // Zeroed, so that zlib takes its own allocators, and boxed: zlib's state
    // points back at the stream, which mustn't move.
    let mut boxed = Box::new(std::mem::MaybeUninit::<z::z_stream>::zeroed());
    let stream = boxed.as_mut_ptr();
    let version = unsafe { z::zlibVersion() };
    let status = unsafe { z::deflateInit2_(stream, 9, z::Z_DEFLATED, if raw { -15 } else { 15 }, 9, z::Z_FILTERED, version, std::mem::size_of::<z::z_stream>() as i32) };
    if status != z::Z_OK {
        return Err(format!("zlib: deflateInit2 {status}"));
    }
    let mut out = Vec::new();
    let mut buffer = vec![0u8; 1 << 16];
    for (i, part) in parts.iter().enumerate() {
        let flush = if i + 1 == parts.len() { z::Z_FINISH } else { z::Z_FULL_FLUSH };
        let mut bytes = Vec::new();
        unsafe {
            (*stream).next_in = part.as_ptr() as *mut u8;
            (*stream).avail_in = part.len() as u32;
        }
        loop {
            let status = unsafe {
                (*stream).next_out = buffer.as_mut_ptr();
                (*stream).avail_out = buffer.len() as u32;
                z::deflate(stream, flush)
            };
            if status != z::Z_OK && status != z::Z_STREAM_END && status != z::Z_BUF_ERROR {
                unsafe { z::deflateEnd(stream) };
                return Err(format!("zlib: deflate {status}"));
            }
            let left = unsafe { (*stream).avail_out } as usize;
            bytes.extend_from_slice(&buffer[..buffer.len() - left]);
            // Done once zlib leaves room: all input taken and flushed.
            if left != 0 && unsafe { (*stream).avail_in } == 0 {
                break;
            }
        }
        out.push(bytes);
    }
    unsafe { z::deflateEnd(stream) };
    Ok(out)
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn crc32(bytes: &[u8]) -> u32 {
    unsafe { libz_sys::crc32(0, bytes.as_ptr(), bytes.len() as u32) as u32 }
}
