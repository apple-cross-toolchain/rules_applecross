//! A picture brought to a size as ImageIO's thumbnail of it is (`CGImageSourceCreateThumbnailAtIndex`), which is what Xcode
//! stores of an icon's PNG layer wider or higher than the icon. Every rule here is read from what that function and
//! `vImageScale_ARGB8888` return for noise of our own (docs/clean-room/icon-renderer.md, "Light layers in Dark, and pictures
//! larger than the icon").
use crate::image::{resize, Bgra, Rgba};

/// The PNG in `bytes`, whose pixels are `image`, as it is stored: as it is if no wider nor higher than `side`, and else with its
/// width brought to that, or its height where only that is larger (47 pictures of our own). Xcode names the longer side of what
/// it wants, cut to a whole number, so the width can be one less.
pub fn stored(bytes: &[u8], image: &Rgba, side: usize) -> Bgra {
    let larger = if image.width > side { image.width } else { image.height };
    if larger <= side {
        return image.to_bgra();
    }
    let longer = (image.width.max(image.height) as f64 * (side as f64 / larger as f64)) as usize;
    // The PNG's own kind, whatever its pixels are.
    thumbnail(image, bytes.get(25).copied().unwrap_or(0), longer)
}

/// What hasn't been measured of how the PNG in `bytes`, `width` x `height` pixels, is made smaller, for the warning that says so.
pub fn doubt(bytes: &[u8], (width, height): (usize, usize), side: usize) -> Option<&'static str> {
    let larger = if width > side { width } else { height };
    if larger <= side {
        return None;
    }
    let (depth, kind) = (bytes.get(24).copied().unwrap_or(8), bytes.get(25).copied().unwrap_or(0));
    if depth != 8 || kind == 3 || kind & 4 == 0 && crate::image::png_has_alpha(bytes) {
        return Some("in all its pixels: how Xcode makes a PNG smaller that has a palette, a transparent colour or other than 8 bits is not measured");
    }
    let side = (width.max(height) as f64 * (side as f64 / larger as f64)) as usize;
    let (mut w, mut h, mut odd) = (width, height, false);
    while w.max(h) / 2 > side {
        odd |= w % 2 == 1;
        (w, h) = (w / 2, h / 2);
    }
    let longer = w.max(h);
    let of = |v: usize| ((v * side) as f64 / longer as f64).round_ties_even().max(1.0) as usize;
    let (to_w, to_h) = (of(w), of(h));
    // Half a pixel of the shorter side: seen cut once, to an even number.
    if [w, h].iter().any(|v| 2 * ((v * side) % longer) == longer && (v * side) / longer % 2 == 1) {
        return Some("by one row or column: how Xcode rounds the half pixel of its size is not measured");
    }
    let mixed = |from: usize, to: usize| 200 * from < 201 * to;
    if [(w, to_w), (h, to_h)].iter().any(|&(from, to)| from != to && mixed(from, to) != mixed(longer, side)) {
        return Some("in all its pixels: how Xcode makes one of these proportions smaller is not measured");
    }
    // A column as near to one of the source's as to the next: for most widths none or one, for 1,388 pixels 73.
    let (from, to) = (w - 1, to_w - 1);
    if !mixed(longer, side) && to > 0 && (0..=to).any(|i| 2 * (i * from % to) == to) {
        return Some("in some columns of pixels, one for most widths: which of two equally near Xcode takes there is measured for three widths only");
    }
    if kind == 0 && !matches!(to_w % 4, 0 | 3) {
        return Some("in the last three pixels of its last row, which Xcode fills with the one before them in the grey PNGs measured");
    }
    // In which order Xcode multiplies decides a weight for some of them: of the orders that give all that was measured, the plainest is taken.
    if odd {
        return Some("by one level in single pixels (68 in the one case seen): how Xcode rounds the weights for halving an odd width is measured for a few only");
    }
    None
}

/// `image`, whose PNG is of `kind` (0 grey, 4 grey with opacity), with its longer side brought down to `side`: halved for as long
/// as half of it is still longer than that, then by [`resize`], or, where less than 1/200 is left to take off, by mixing
/// neighbours.
fn thumbnail(image: &Rgba, kind: u8, side: usize) -> Bgra {
    let lobes = if kind == 4 { 3 } else { 5 };
    let mut image = Bgra { width: image.width, height: image.height, data: image.data.clone() };
    while image.width.max(image.height) / 2 > side {
        image = halved(&image, lobes);
    }
    let image = Rgba { width: image.width, height: image.height, data: image.data }.to_bgra();
    let longer = image.width.max(image.height);
    let of = |v: usize| ((v * side) as f64 / longer as f64).round_ties_even().max(1.0) as usize;
    let (w, h) = (of(image.width), of(image.height));
    let mut out = if 200 * longer < 201 * side {
        let down = lines(&image, h, true, |at| mix(image.height, h, at));
        lines(&down, w, false, |at| mix(image.width, w, at))
    } else {
        resize(&image, w, h)
    };
    if kind == 0 && w >= 4 {
        // The last three pixels of a grey picture are the one before them (five of our own, 1,023 and 1,024 wide).
        let end = out.data.len();
        out.data.copy_within(end - 16..end - 12, end - 12);
        out.data.copy_within(end - 16..end - 8, end - 8);
    }
    out
}

/// Every column (`down`) or row of `image` brought to `to` pixels, each from its line's values as `taken` of its place says.
fn lines<F: Fn(&dyn Fn(usize) -> i32) -> u8>(image: &Bgra, to: usize, down: bool, taken: impl Fn(usize) -> F) -> Bgra {
    let (w, h) = if down { (image.width, to) } else { (to, image.height) };
    let (across, along) = if down { (image.width, image.width * 4) } else { (image.height, 4) };
    let mut data = vec![0u8; w * h * 4];
    for at in 0..to {
        let value = taken(at);
        for other in 0..across {
            let (from, into) = if down { (other * 4, (at * w + other) * 4) } else { (other * image.width * 4, (other * w + at) * 4) };
            for c in 0..4 {
                data[into + c] = value(&|i| i32::from(image.data[from + i * along + c]));
            }
        }
    }
    Bgra { width: w, height: h, data }
}

/// Two neighbours mixed: what lies between them in eighths, and of the farther one a half, a quarter, an eighth or a sixteenth,
/// each share cut to a whole number.
fn mix(from: usize, to: usize, at: usize) -> impl Fn(&dyn Fn(usize) -> i32) -> u8 {
    let c = (at as f64 + 0.5) / f64::from(to as f32 / from as f32) - 0.5;
    let (first, between) = (c.floor() as usize, c - c.floor());
    let eighths = (between * 8.0 + 0.5).floor() as usize;
    let second = (first + 1).min(from - 1);
    let (near, far, step) = if eighths < 4 || eighths == 4 && between <= 0.5 { (first, second, eighths) } else { (second, first, 8 - eighths) };
    move |value: &dyn Fn(usize) -> i32| {
        let (a, b) = (value(near), value(far));
        if step == 0 { a as u8 } else { (a - (a >> (5 - step)) + (b >> (5 - step))) as u8 }
    }
}

/// Half as wide and high, both cut to whole numbers, in strips of 256 rows that know nothing of each other (an odd last row
/// counts nowhere): first down the columns, then along the rows.
fn halved(image: &Bgra, lobes: i32) -> Bgra {
    let (row, w) = (image.width * 4, (image.width / 2).max(1));
    let mut data = Vec::with_capacity(w * image.height * 2);
    for strip in image.data.chunks(256 * row) {
        let h = strip.len() / row / 2;
        let strip = Bgra { width: image.width, height: 2 * h, data: strip[..2 * h * row].to_vec() };
        let down = lines(&strip, h, true, |at| weighed(2 * h, h, at, lobes));
        data.extend(lines(&down, w, false, |at| weighed(image.width, w, at, lobes)).data);
    }
    Bgra { width: w, height: data.len() / (w * 4), data }
}

/// One pixel of a half: the source's around it, weighed by [`weights`] of where its middle lies in 1/32 of a pixel.
fn weighed(from: usize, to: usize, at: usize, lobes: i32) -> impl Fn(&dyn Fn(usize) -> i32) -> u8 {
    let place = (((at as f64 + 0.5) / f64::from(to as f32 / from as f32) - 0.5) * 32.0 + 0.5).floor() as i64;
    let last = from as i64 - 1;
    let taps: Vec<(usize, i32)> = weights(from as f32 / to as f32, place.rem_euclid(32), lobes as f32)
        .into_iter()
        .map(|(j, w)| ((place.div_euclid(32) + j).clamp(0, last) as usize, w))
        .collect();
    move |value: &dyn Fn(usize) -> i32| ((taps.iter().map(|&(j, w)| value(j) * w).sum::<i32>() + 8192) >> 14).clamp(0, 255) as u8
}

/// Lanczos' kernel of some `lobes`, `scale` wide, `part`/32 past a pixel's middle, in 1/16384: a small number is added to every
/// weight before it is cut to a whole one, found by halving the range from 0 to 1 until the sum is at most one off; the largest
/// weight takes that one. The kernel and its sum in single precision, the share of the sum in double: for a few odd sizes that
/// decides a weight.
fn weights(scale: f32, part: i64, lobes: f32) -> Vec<(i64, i32)> {
    let kernel = |x: f32| {
        let sinc = |x: f32| (std::f32::consts::PI * x).sin() / (std::f32::consts::PI * x);
        if x == 0.0 { 1.0 } else { sinc(x) * sinc(x / lobes) }
    };
    let taps: Vec<(i64, f32)> = (-12..14)
        .map(|j: i64| (j, (j as f32 - part as f32 / 32.0) / scale))
        .filter(|(_, x)| x.abs() < lobes)
        .map(|(j, x)| (j, kernel(x)))
        .filter(|(_, w)| w.abs() > 1e-6)
        .collect();
    let total: f32 = taps.iter().map(|t| t.1).sum();
    let (mut low, mut high) = (0.0f64, 1.0f64);
    loop {
        let more = (low + high) / 2.0;
        let mut whole: Vec<(i64, i32)> = taps.iter().map(|&(j, w)| (j, (f64::from(w) / f64::from(total) * 16384.0 + more) as i32)).collect();
        let left = 16384 - whole.iter().map(|t| t.1).sum::<i32>();
        if left.abs() <= 1 || high - low < 1e-6 {
            let largest = whole.iter_mut().rev().max_by_key(|t| t.1).expect("a kernel has weights");
            largest.1 += left;
            return whole;
        }
        if left > 0 { low = more } else { high = more }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Noise of our own as PNGs of every kind, at a longer side of 1,024: the hashes are of what ImageIO returned for the same
    /// (macOS 27.0.1, 26A434).
    #[test]
    fn noise_as_imageio_brings_it_down() {
        for (width, height, kind, channels, seed, want) in [
            (2601, 2500, 4, 2, 4014706326, "7b026dd3dc313f0a590ab5a87ce585e7"),
            (1027, 1000, 0, 1, 3621867354, "d4af1b7a23e615a198e9f9be6c8e379a"),
            (1027, 1000, 6, 4, 2388075058, "72f64946f9df82ca5445ae334c10e742"),
            (1027, 1000, 4, 2, 3056594834, "08b1f23fc27f42203f774f6cb75eab05"),
            (1027, 1000, 2, 3, 3543196738, "2347a6d1e7b1766768d41bb475be8063"),
            (2055, 1031, 2, 1, 1910220065, "5ab922887663c9f991b7fc28506f3ca1"),
            (1537, 2050, 2, 1, 933450236, "7caf9e9676010be7f7829532f34ff755"),
            (1026, 1025, 2, 1, 1331371150, "f7aa22af38393b63f7577103efd3d513"),
            (1029, 700, 2, 1, 2388818105, "597db92902c6009c4aa77537ff840099"),
            (1500, 1028, 2, 1, 1480248037, "de745f604067b6acdf746115a9ab3f1b"),
            (2600, 300, 2, 1, 2307053781, "2bf82872b3f9370445e61d8092b69d5a"),
        ] {
            let mut seed: u32 = seed;
            let mut next = || {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                (seed >> 24) as u8
            };
            let data = (0..width * height)
                .flat_map(|_| {
                    let p: Vec<u8> = (0..channels).map(|_| next()).collect();
                    match channels {
                        1 => [p[0], p[0], p[0], 255],
                        2 => [p[0], p[0], p[0], p[1]],
                        3 => [p[0], p[1], p[2], 255],
                        _ => [p[0], p[1], p[2], p[3]],
                    }
                })
                .collect();
            let got = thumbnail(&Rgba { width, height, data }, kind, 1024);
            let hash: String = crate::md5::digest(&got.data).iter().map(|b| format!("{b:02x}")).collect();
            assert_eq!(hash, want, "{width}x{height} of kind {kind}");
        }
    }

    /// What isn't measured is said: palettes, a size of half a pixel, a column between two, a grey width.
    #[test]
    fn doubts_about_sizes_and_kinds() {
        let doubt = |kind: u8, size: (usize, usize)| {
            let mut png = vec![0; 26];
            (png[24], png[25]) = (8, kind);
            super::doubt(&png, size, 1024).map(|d| d.split(':').next().unwrap().split(", which").next().unwrap().to_string())
        };
        assert_eq!(doubt(3, (1024, 1024)), None);
        assert_eq!(doubt(3, (1025, 1024)).as_deref(), Some("in all its pixels"));
        assert_eq!(doubt(2, (2400, 1600)), None);
        assert_eq!(doubt(2, (2048, 1025)), None);
        assert_eq!(doubt(2, (2400, 2401)), None);
        assert_eq!(doubt(2, (2401, 2400)).as_deref(), Some("by one level in single pixels (68 in the one case seen)"));
        assert_eq!(doubt(2, (4102, 4102)).as_deref(), Some("by one level in single pixels (68 in the one case seen)"));
        assert_eq!(doubt(2, (2048, 1027)).as_deref(), Some("by one row or column"));
        assert_eq!(doubt(2, (1030, 220)).as_deref(), Some("in all its pixels"));
        assert_eq!(doubt(2, (1000, 1501)).as_deref(), None);
        assert_eq!(doubt(2, (1700, 1700)).as_deref(), Some("in some columns of pixels, one for most widths"));
        assert_eq!(doubt(0, (1025, 1100)), None);
        assert_eq!(doubt(0, (1000, 1510)).as_deref(), Some("in the last three pixels of its last row"));
    }

    /// The width decides, and the height only where the width is none too large; the longer side is cut to a whole number.
    #[test]
    fn sizes_as_xcode_stores_them() {
        for ((w, h), want) in [((1600, 2400), (1024, 1536)), ((700, 1030), (696, 1024)), ((1025, 1100), (1023, 1098)), ((1700, 1700), (1023, 1023)), ((2048, 1025), (1024, 512)), ((1024, 900), (1024, 900))] {
            let got = stored(&[0; 26], &Rgba { width: w, height: h, data: vec![255; w * h * 4] }, 1024);
            assert_eq!((got.width, got.height), want, "{w}x{h}");
        }
    }
}
