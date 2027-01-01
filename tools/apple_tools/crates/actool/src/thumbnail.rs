//! A picture brought to a size as ImageIO's thumbnail of it is (`CGImageSourceCreateThumbnailAtIndex`), which is what Xcode
//! stores of an icon's PNG layer wider or higher than the icon. Every rule here is read from what that function and
//! `vImageScale_ARGB8888` return for noise of our own (docs/clean-room/icon-renderer.md, "Light layers in Dark, and pictures
//! larger than the icon").
use crate::image::{filtered, png_has_alpha, raise_opacity, rest_between_two, Bgra, Rgba};

/// The PNG in `bytes`, whose pixels are `image`, as it is stored: as it is if no wider nor higher than `side`, and else with its
/// width brought to that, or its height where only that is larger (47 pictures of our own).
pub fn stored(bytes: &[u8], image: &Rgba, side: usize) -> Bgra {
    let Some(longer) = wanted((image.width, image.height), side) else {
        return image.to_bgra();
    };
    let mut out = thumbnail(image, Kind::of(bytes), longer);
    if Kind::of(bytes) == Kind::FadedGrey {
        // Xcode takes the opacity off what the function returns, and multiplies it in again.
        for pixel in out.data.chunks_exact_mut(4) {
            let (grey, opacity) = (pixel[0] as u32, pixel[3] as u32);
            pixel[..3].fill(((undone(grey, opacity) * opacity + 127) / 255) as u8);
        }
    }
    out
}

/// A grey without the opacity it was multiplied with: times a whole number of 65,536ths for one over the opacity, cut short, half
/// the opacity added before. 2,080 of the 32,294 pairs in two of our pictures are another grey once multiplied again, and all of
/// them are Xcode's.
fn undone(grey: u32, opacity: u32) -> u32 {
    if opacity == 0 { 0 } else { (((grey * 255 + opacity / 2) * (65536 / opacity)) >> 16).min(255) }
}

/// The longer side Xcode asks for of a picture of some size, `None` for one that is stored as it is: cut to a whole number, so
/// the width can be one less than `side`.
fn wanted((width, height): (usize, usize), side: usize) -> Option<usize> {
    let larger = if width > side { width } else { height };
    (larger > side).then(|| (width.max(height) as f64 * (side as f64 / larger as f64)) as usize)
}

/// How many times smaller a picture is made before the rest is filtered: a power of two, its longer side staying above `to`.
fn step(longer: usize, to: usize) -> usize {
    std::iter::successors(Some(1), |k| Some(2 * k)).find(|k| longer / (2 * k) <= to).expect("halves end at nothing")
}

/// Whether the PNG in `bytes` has no row or no column left at its size where it is made smaller in one step.
pub fn vanishes(bytes: &[u8], size: (usize, usize), side: usize) -> bool {
    Kind::of(bytes) != Kind::Palette && wanted(size, side).is_some_and(|to| size.0.min(size.1) < step(size.0.max(size.1), to))
}

/// What isn't known of how the PNG in `bytes` is stored at its size, for the warning that says so; `grey` is whether all its
/// pixels are, whatever its kind.
pub fn doubt(bytes: &[u8], size: (usize, usize), side: usize, grey: bool) -> Option<&'static str> {
    let to = wanted(size, side)?;
    if grey && Kind::of(bytes) == Kind::Colour && png_has_alpha(bytes) {
        return Some("by one level in some of its pixels: how Xcode rounds a PNG of colours that are all grey, with opacity, is not measured");
    }
    let by = if Kind::of(bytes) == Kind::Palette { 1 } else { step(size.0.max(size.1), to) };
    if by > 4 {
        return Some("in all its pixels: how Xcode makes a PNG eight or more times smaller is not measured");
    }
    if size.0.min(size.1) < 90 {
        return Some("in all its pixels: how Xcode makes a PNG smaller that is less than 90 pixels wide or high is not measured");
    }
    let (from, to) = sizes((size.0 / by, rows(size.1, by)), to);
    if !mixed(from.0, to.0) && rest_between_two(from.0, to.0) {
        return Some("by one level in one column: it lies exactly between two, and that each of them takes half of what the rounded weights leave is measured for rows alone");
    }
    (size.0 % by != 0).then_some("by one level in some of its columns (8 of 42 such widths had it that were not learned from): the order in which Xcode computes its weights is not fully known")
}

/// The size of a picture once made smaller in one step, and the one it is then brought to, its longer side being `side`.
fn sizes(from: (usize, usize), side: usize) -> ((usize, usize), (usize, usize)) {
    let of = |v: usize| ((v * side) as f64 / from.0.max(from.1) as f64).round_ties_even().max(1.0) as usize;
    (from, (of(from.0), of(from.1)))
}

/// How many rows are left of `height` made `by` times less in strips of 256.
fn rows(height: usize, by: usize) -> usize {
    height / 256 * (256 / by) + height % 256 / by
}

/// Whether a side is so little shortened that its neighbours are mixed and not filtered.
fn mixed(from: usize, to: usize) -> bool {
    200 * to >= 199 * from
}

/// What decides how a PNG is made smaller.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// Grey, without opacity.
    Grey,
    /// Grey with an opacity or a transparent colour.
    FadedGrey,
    /// A palette without opacities, which is never halved.
    Palette,
    /// Any other.
    Colour,
}

impl Kind {
    fn of(bytes: &[u8]) -> Kind {
        match (bytes.get(25).copied().unwrap_or(0), png_has_alpha(bytes)) {
            (0, false) => Kind::Grey,
            (0 | 4, _) => Kind::FadedGrey,
            (3, false) => Kind::Palette,
            _ => Kind::Colour,
        }
    }
}

/// `image` with its longer side brought down to `side`: made 2, 4, ... times smaller for as long as that leaves it longer, then
/// each side for itself by [`filtered`], across and then down, or, where no more than 1/200 is to be taken off, after that by
/// mixing neighbours, down and then across.
fn thumbnail(image: &Rgba, kind: Kind, side: usize) -> Bgra {
    let by = if kind == Kind::Palette { 1 } else { step(image.width.max(image.height), side) };
    let image = Bgra { width: image.width, height: image.height, data: image.data.clone() };
    let image = if by > 1 { lessened(&image, by, if kind == Kind::FadedGrey { 3 } else { 5 }) } else { image };
    let image = Rgba { width: image.width, height: image.height, data: image.data }.to_bgra();
    let (_, (w, h)) = sizes((image.width, image.height), side);
    let mut out = image;
    if !mixed(out.width, w) {
        out = filtered(&out, w, false);
    }
    if !mixed(out.height, h) {
        out = filtered(&out, h, true);
    }
    raise_opacity(&mut out);
    if out.height != h {
        out = lines(&out, h, true, |at| mix(out.height, h, at));
    }
    if out.width != w {
        out = lines(&out, w, false, |at| mix(out.width, w, at));
    }
    if kind == Kind::Grey && w >= 4 {
        // The last three pixels of a grey picture are the one before them (ten of our own, of every width's rest by four).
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

/// `by` times less wide and high, both cut to whole numbers, in strips of 256 rows that know nothing of each other (last rows that
/// don't make one count nowhere): first down the columns, then along the rows.
fn lessened(image: &Bgra, by: usize, lobes: i32) -> Bgra {
    let (row, w) = (image.width * 4, (image.width / by).max(1));
    let mut data = Vec::with_capacity(w * image.height * 4 / by);
    for strip in image.data.chunks(256 * row) {
        let h = strip.len() / row / by;
        let strip = Bgra { width: image.width, height: by * h, data: strip[..by * h * row].to_vec() };
        let down = lines(&strip, h, true, |at| weighed(by * h, h, at, lobes, by));
        data.extend(lines(&down, w, false, |at| weighed(image.width, w, at, lobes, by)).data);
    }
    Bgra { width: w, height: data.len() / (w * 4), data }
}

/// One pixel of a smaller picture: the source's around it, weighed by [`weights`] of where its middle lies, in 1/32 of a pixel for
/// a half and 1/16 for a quarter.
fn weighed(from: usize, to: usize, at: usize, lobes: i32, by: usize) -> impl Fn(&dyn Fn(usize) -> i32) -> u8 {
    let parts = (64 / by as i64).max(1);
    let place = (((at as f64 + 0.5) / f64::from(to as f32 / from as f32) - 0.5) * parts as f64 + 0.5).floor() as i64;
    let last = from as i64 - 1;
    let taps: Vec<(usize, i32)> = weights(to as f32 / from as f32, place.rem_euclid(parts) as f32 / parts as f32, lobes as f32)
        .into_iter()
        .map(|(j, w)| ((place.div_euclid(parts) + j).clamp(0, last) as usize, w))
        .collect();
    move |value: &dyn Fn(usize) -> i32| ((taps.iter().map(|&(j, w)| value(j) * w).sum::<i32>() + 8192) >> 14).clamp(0, 255) as u8
}

/// The sine in single precision, rounded once: `f32::sin` is the C library's, whose last place differs from one to the next.
fn sine(v: f32) -> f32 {
    (v as f64).sin() as f32
}

/// Lanczos' kernel of some `lobes` for pixels that are `step` of the wanted ones, `part` of one past a pixel's middle, in 1/16384:
/// a small number is added to every weight before it is cut to a whole one, found by halving the range from 0 to 1 until the sum
/// is at most one off; the largest weight takes that one. All of it in single precision and from left to right, as written: for
/// some odd sizes that decides a weight. That isn't the whole order of Xcode's steps: of 42 odd widths of ours that had no part in
/// finding it 8 have a weight or more that is one unit off.
fn weights(step: f32, part: f32, lobes: f32) -> Vec<(i64, i32)> {
    let kernel = |x: f32| {
        let a = std::f32::consts::PI * x;
        if x == 0.0 { 1.0 } else { lobes * sine(a) * sine(a / lobes) / a / a }
    };
    let reach = (lobes / step).ceil() as i64 + 1;
    let taps: Vec<(i64, f32)> = (-reach..=reach)
        .map(|j| (j, (j as f32 - part) * step))
        .filter(|(_, x)| x.abs() < lobes)
        .map(|(j, x)| (j, kernel(x)))
        .filter(|(_, w)| w.abs() > 1e-7)
        .collect();
    let total: f32 = taps.iter().map(|t| t.1).sum();
    let (mut low, mut high) = (0.0f32, 1.0f32);
    loop {
        let more = (low + high) / 2.0;
        let mut whole: Vec<(i64, i32)> = taps.iter().map(|&(j, w)| (j, (w / total * 16384.0 + more) as i32)).collect();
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
            let got = thumbnail(&Rgba { width, height, data }, match kind { 0 => Kind::Grey, 4 => Kind::FadedGrey, _ => Kind::Colour }, 1024);
            let hash: String = crate::md5::digest(&got.data).iter().map(|b| format!("{b:02x}")).collect();
            assert_eq!(hash, want, "{width}x{height} of kind {kind}");
        }
    }

    /// What isn't measured is said, and a picture of which no row is left is known.
    #[test]
    fn doubts_about_sizes() {
        let png = |kind: u8| [vec![0; 24], vec![8, kind]].concat();
        let kinds = ["eight or more", "less than 90", "exactly between two", "not fully known"];
        let doubt = |size| super::doubt(&png(2), size, 1024, false).map(|d| kinds.iter().position(|k| d.contains(k)).unwrap());
        assert_eq!([(4, 512), (4, 1500), (6, 1024), (6, 1500)].map(|(kind, w)| super::doubt(&png(kind), (w, 512), 1024, true).is_some()), [false, false, false, true]);
        assert_eq!([doubt((1024, 1024)), doubt((1024, 20)), doubt((2402, 2400)), doubt((8196, 2000)), doubt((1500, 90))], [None; 5]);
        assert_eq!([doubt((8200, 2000)), doubt((1000, 8300))], [Some(0); 2]);
        assert_eq!([doubt((1500, 89)), doubt((3, 1025))], [Some(1); 2]);
        assert_eq!([doubt((93, 1465)), doubt((1465, 93)), doubt((3072, 1023)), doubt((1566, 350))], [Some(2), None, None, None]);
        assert_eq!(super::doubt(&png(3), (2420, 300), 1024, false), None);
        assert_eq!([doubt((2401, 2400)), doubt((4917, 801)), doubt((1501, 400))], [Some(3), Some(3), None]);
        assert_eq!([(5000, 3), (2050, 1), (1, 2050), (4, 8300)].map(|s| vanishes(&png(2), s, 1024)), [true; 4]);
        assert_eq!([(5000, 4), (2050, 2), (2049, 1), (1000, 1), (8, 8300)].map(|s| vanishes(&png(2), s, 1024)), [false; 5]);
        assert!(!vanishes(&png(3), (5000, 3), 1024));
    }

    /// Greys and opacities of two of our pictures, premultiplied, as the function returned them, and the grey Xcode stored: where
    /// it decides whether half the opacity is added first or a half at the end.
    #[test]
    fn greys_with_opacity_as_xcode_rounds_them() {
        for (grey, opacity, want) in [(25, 223, 24), (36, 232, 36), (43, 252, 43), (45, 236, 44), (50, 238, 50), (75, 243, 74), (135, 236, 135), (154, 173, 153), (196, 220, 196), (202, 235, 201), (209, 247, 208), (224, 224, 224), (225, 243, 224), (233, 240, 233)] {
            assert_eq!((undone(grey, opacity) * opacity + 127) / 255, want, "{grey} at {opacity}");
        }
    }

    /// data/sines.txt: a library with another sine is noticed here and not in a picture.
    #[test]
    fn sines_to_the_last_place() {
        let bits = |v: &str| f32::from_bits(u32::from_str_radix(v, 16).unwrap());
        let pairs: Vec<_> = include_str!("../data/sines.txt").lines().filter(|l| !l.starts_with('#')).flat_map(|l| l.split(' ')).map(|p| p.split_once(':').unwrap()).collect();
        assert_eq!(pairs.len(), 400);
        let wrong: Vec<_> = pairs.iter().filter(|(v, want)| sine(bits(v)) != bits(want)).collect();
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    /// Weights read from the pixels of three widths for which the order of the arithmetic decides (a distance with only its first
    /// product rounded gives others): the width, what it is made in one step, the place in 1/32, the first pixel and its weights.
    #[test]
    fn weights_of_odd_widths() {
        for (width, to, part, first, want) in [
            (7401, 1850, 16, -19, vec![2, 21, 38, 24, -34, -110, -143, -74, 94, 277, 339, 170, -209, -619, -771, -407, 542, 1879, 3184, 3989, 3989, 3184, 1879, 542, -407, -771, -619, -209, 170, 339, 277, 94, -74, -143, -110, -34, 24, 38, 21, 2]),
            (3441, 1720, 27, -9, vec![2, 73, -41, -287, 115, 685, -257, -1552, 652, 5929, 8110, 4283, -541, -1354, 223, 605, -98, -245, 32, 50]),
            (3067, 1533, 24, -9, vec![5, 77, -69, -286, 188, 677, -419, -1542, 1087, 6368, 7976, 3759, -813, -1239, 340, 556, -149, -222, 48, 42]),
        ] {
            let got: Vec<_> = weights(to as f32 / width as f32, part as f32 / 32.0, 5.0).into_iter().filter(|t| t.1 != 0).collect();
            let want: Vec<_> = (first..).zip(want).filter(|t| t.1 != 0).collect();
            assert_eq!(got, want, "{width}, {part}/32");
        }
    }

    /// The flattest there are still have a row and a column, whatever is left of them.
    #[test]
    fn flat_pictures_are_drawn() {
        let flat = thumbnail(&Rgba { width: 5000, height: 3, data: vec![200; 5000 * 3 * 4] }, Kind::Palette, 1024);
        assert_eq!((flat.width, flat.height), (1024, 1));
        for (width, height) in [(5000, 4), (2050, 2), (2049, 1), (2050, 3), (3, 2050), (7, 5001), (1025, 1), (8200, 9)] {
            for kind in [Kind::Grey, Kind::FadedGrey, Kind::Palette, Kind::Colour] {
                let got = thumbnail(&Rgba { width, height, data: vec![200; width * height * 4] }, kind, 1024);
                assert_eq!(got.width.max(got.height), 1024, "{width}x{height}");
                assert!(got.width.min(got.height) > 0 && got.data.len() == got.width * got.height * 4, "{width}x{height}");
            }
        }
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
