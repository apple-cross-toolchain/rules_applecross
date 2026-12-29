//! Image stacks as app icons: tvOS brand assets' layered icon and visionOS's
//! solid image stack (docs/clean-room/actool.md). Each layer's image is
//! stored as `dmp2`, with the stack, its flattened composite and, by
//! platform, a radiosity image (tvOS) or two textures per layer (visionOS).
//!

use crate::car::{self, Rendition, StackLayer};
use crate::image::{self, Rgba};
use crate::{dmp2, name_identifier, read_json};
use std::path::Path;

pub struct Layer {
    /// The layer's facet, "Stack/Layer/Content".
    pub facet: String,
    pub filename: String,
    pub image: Rgba,
    /// Whether its PNG has alpha (a colour type with it, or tRNS).
    pub alpha_channel: bool,
}

/// A stack's layers, front to back as its Contents.json lists them.
pub struct Stack {
    pub name: String,
    pub layers: Vec<Layer>,
}

/// Reads an image stack whose layers (`layer_ext` directories) each hold one
/// image of `idiom` at each of `scales`: a stack of their images per scale.
pub fn read<const N: usize>(dir: &Path, layer_ext: &str, idiom: &str, scales: [&str; N]) -> Result<[Stack; N], String> {
    let mut stacks = Vec::new();
    for scale in scales {
        stacks.push(read_scale(dir, layer_ext, idiom, scale, N)?);
    }
    stacks.try_into().map_err(|_| "scales".to_string())
}

/// The scales of `dir`'s first layer's images, as its Contents.json has them.
pub fn scales(dir: &Path) -> Result<Vec<String>, String> {
    let contents = read_json(&dir.join("Contents.json"))?;
    let first = dir.join(contents["layers"][0]["filename"].as_str().unwrap_or("")).join("Content.imageset/Contents.json");
    let images = read_json(&first)?;
    Ok(images["images"].as_array().map(|a| a.iter().filter(|i| !i["filename"].is_null()).filter_map(|i| i["scale"].as_str().map(String::from)).collect()).unwrap_or_default())
}

fn read_scale(dir: &Path, layer_ext: &str, idiom: &str, scale: &str, count: usize) -> Result<Stack, String> {
    let name = dir.file_stem().unwrap().to_string_lossy().into_owned();
    let contents = read_json(&dir.join("Contents.json"))?;
    let listed = contents["layers"].as_array().ok_or_else(|| format!("{}: image stack has no layers list", dir.display()))?;
    let mut layers = Vec::new();
    for l in listed {
        let file = l["filename"].as_str().ok_or_else(|| format!("{}: a layer without a filename", dir.display()))?;
        let (stem, ext) = file.rsplit_once('.').unwrap_or((file, ""));
        if ext != layer_ext {
            return Err(format!("{}: {file} is not a {layer_ext} directory, which this actool doesn't support", dir.display()));
        }
        let set = dir.join(file).join("Content.imageset");
        let images = read_json(&set.join("Contents.json"))?;
        let images: Vec<&serde_json::Value> = images["images"].as_array().map(|a| a.iter().filter(|i| !i["filename"].is_null()).collect()).unwrap_or_default();
        if images.len() != count {
            return Err(format!("{}: layers with other than one image a scale are not supported by this actool", set.display()));
        }
        let Some(image) = images.iter().find(|i| i["scale"].as_str() == Some(scale)) else {
            return Err(format!("{}: a layer without the {scale} image the others have is not supported by this actool", set.display()));
        };
        if image["idiom"].as_str() != Some(idiom) {
            return Err(format!("{}: only a {idiom} image at {scale} is supported by this actool", set.display()));
        }
        let filename = image["filename"].as_str().unwrap().to_string();
        let path = set.join(&filename);
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        image::check_color_management(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        image::check_depth(&bytes, false).map_err(|e| format!("{}: {e}", path.display()))?;
        let image = image::decode_png(&bytes)?;
        layers.push(Layer { facet: format!("{name}/{stem}/Content"), filename, image, alpha_channel: image::png_has_alpha(&bytes) });
    }
    if layers.len() < 2 {
        return Err(format!("{}: image stacks of fewer than two layers are not supported by this actool", dir.display()));
    }
    Ok(Stack { name, layers })
}

/// Xcode's errors for a stack whose last layer with an image doesn't fill it
/// or isn't opaque, which fail rules_apple's build: `size` in points, on
/// every platform and whether or not the stack compiles (250 probes on five
/// platforms, and 528 of tvOS's and visionOS's). Of images at several scales it checks
/// the lowest one's (13 probes).
pub fn check_last_layer(dir: &Path, size: Option<(usize, usize)>, solid: bool) -> Result<(), String> {
    let layers = read_json(&dir.join("Contents.json"))?["layers"].as_array().cloned().unwrap_or_default();
    let kind = if solid { "visionOS App Icon Layer" } else { "image stack layer" };
    for l in layers.iter().rev() {
        let file = l["filename"].as_str().unwrap_or("");
        let set = dir.join(file).join("Content.imageset");
        let contents = set.join("Contents.json");
        if !contents.is_file() {
            continue;
        }
        let images: Vec<serde_json::Value> = read_json(&contents)?["images"].as_array().map(|a| a.iter().filter(|i| !i["filename"].is_null()).cloned().collect()).unwrap_or_default();
        if images.is_empty() {
            // A file the layer doesn't name counts for some of Xcode's checks.
            if std::fs::read_dir(&set).is_ok_and(|mut d| d.any(|e| e.is_ok_and(|e| e.file_name() != "Contents.json"))) {
                return Err(format!("{}: a stack's layer with a file it doesn't name is not supported by this actool", set.display()));
            }
            continue;
        }
        let name = file.rsplit_once('.').map_or(file, |f| f.0);
        let mut scaled = Vec::new();
        for i in &images {
            let scale = i["scale"].as_str().map_or(Some(1), |s| s.strip_suffix('x').and_then(|s| s.parse::<usize>().ok())).ok_or_else(|| format!("{}: scale {}", set.display(), i["scale"]))?;
            scaled.push((scale, i["filename"].as_str().unwrap_or("")));
        }
        scaled.sort();
        let (scale, file) = scaled[0];
        let path = set.join(file);
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let image = image::decode_png(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        // (A stack outside brand assets is as large as that layer.)
        if size.is_some_and(|size| (image.width, image.height) != (size.0 * scale, size.1 * scale)) {
            return Err(format!("{}: error: The last {kind} with content, “{name}”, must exactly fill the image stack.", dir.display()));
        }
        // It names the first pixel of the lowest alpha.
        let (alpha, at) = image.data.chunks_exact(4).enumerate().map(|(i, p)| (p[3], i)).min().unwrap_or((255, 0));
        if alpha != 255 {
            return Err(format!("{}: error: The last {kind} with content, “{name}”, must be a fully opaque bitmap. The pixel at position ({}, {}) has an alpha value of {alpha}.", dir.display(), at % image.width, at / image.width));
        }
        return Ok(());
    }
    Ok(())
}

/// The layers composited back to front, centred on a `width` x `height`
/// canvas: source over, in premultiplied 8-bit, as Xcode rounds it.
fn flatten(stack: &Stack, width: usize, height: usize) -> Result<Vec<u8>, String> {
    let mut out = vec![0u8; width * height * 4];
    for l in stack.layers.iter().rev() {
        let (w, h) = (l.image.width, l.image.height);
        if w > width || h > height || !(width - w).is_multiple_of(2) || !(height - h).is_multiple_of(2) {
            return Err(format!("{}: a {w}x{h} layer on a {width}x{height} stack is not supported by this actool", l.filename));
        }
        let (x0, y0) = ((width - w) / 2, (height - h) / 2);
        let src = l.image.premultiplied_bgra();
        for y in 0..h {
            for x in 0..w {
                let s = &src[(y * w + x) * 4..][..4];
                let o = ((y + y0) * width + x + x0) * 4;
                let a = s[3] as u32;
                for c in 0..4 {
                    out[o + c] = s[c] + ((out[o + c] as u32 * (255 - a) + 127) / 255) as u8;
                }
            }
        }
    }
    Ok(out)
}

/// The smallest image CoreUI keeps unpacked at 1x (iconset.rs).
pub(crate) const PACKING_AREA: usize = 18050;

fn layer_images(stack: &Stack, scale: u32, idiom: u16, renditions: &mut Vec<Rendition>) -> Result<(), String> {
    for (i, l) in stack.layers.iter().enumerate() {
        let (w, h) = (l.image.width, l.image.height);
        if w * h <= PACKING_AREA * scale as usize {
            return Err(format!("{}: layers small enough to pack into an atlas are not supported by this actool", l.filename));
        }
        let bgra = l.image.premultiplied_bgra();
        // Xcode flags the back layer opaque by its pixels, and grey ones,
        // the others by their PNG having no alpha.
        let back = i + 1 == stack.layers.len();
        let gray = l.image.is_gray();
        let opaque = if back || gray { bgra.chunks_exact(4).all(|p| p[3] == 255) } else { !l.alpha_channel };
        // A grey one as an image set's: two channels, whatever its PNG has.
        let payload = if gray {
            let ga: Vec<u8> = bgra.chunks_exact(4).flat_map(|p| [p[0], p[3]]).collect();
            dmp2::encode_gray(w, h, &ga, opaque)
        } else {
            dmp2::encode(w, h, &bgra, opaque)
        }
        .map_err(|e| format!("{}: {e}", l.filename))?;
        let (pixels, opaque) = if gray { (car::Pixels::Gray, opaque) } else { (car::Pixels::Bgra, true) };
        renditions.push(Rendition {
            attrs: vec![(car::ATTR_SCALE, scale as u16), (car::ATTR_IDIOM, idiom), (car::ATTR_IDENTIFIER, name_identifier(&l.facet)), (car::ATTR_ELEMENT, car::ELEMENT_ICON), (car::ATTR_PART, car::PART_STACK)],
            csi: car::dmp2_pixels_csi(&l.filename, w as u32, h as u32, scale, 16, pixels, opaque, &payload, None),
        });
    }
    Ok(())
}

fn flattened(stack: &Stack, flat: &[u8], width: usize, height: usize, scale: u32, idiom: u16) -> Rendition {
    let stride = car::stride(width);
    let payload = car::bitmap_payload(&car::padded(flat, width, height), stride, height, 3);
    Rendition {
        attrs: vec![(car::ATTR_SCALE, scale as u16), (car::ATTR_IDIOM, idiom), (car::ATTR_IDENTIFIER, name_identifier(&stack.name)), (car::ATTR_ELEMENT, car::ELEMENT_ICON), (car::ATTR_PART, car::PART_FLATTENED_IMAGE)],
        csi: car::stack_image_csi(&format!("ZZZZFlattenedImage-{scale}.1.0-gamut0"), width as u32, height as u32, scale, &payload),
    }
}

fn stack_rendition(stack: &Stack, width: u32, height: u32, layout: u16, layers: Vec<StackLayer>) -> Rendition {
    Rendition {
        attrs: vec![(car::ATTR_SCALE, 1), (car::ATTR_IDENTIFIER, name_identifier(&stack.name)), (car::ATTR_ELEMENT, car::ELEMENT_ICON), (car::ATTR_PART, car::PART_STACK)],
        csi: car::stack_csi(width, height, layout, &layers),
    }
}

/// tvOS's radiosity image (docs/clean-room/actool.md), as Xcode computes
/// it: on a canvas 80 px larger than the stack, the composite's lower two
/// thirds 40 px in from the left and the top, blurred by vImage (a Gaussian
/// of 40 px each side in 14-bit weights rounded down, across then down,
/// rounding to 8 bits after each pass); then each 32 px cell is the pixels'
/// weighted sum in single precision: the rows accumulated top to bottom
/// with fused multiply-adds (vDSP_vsma) at the cubic's weights 0.224975064
/// and -0.162475064 per block of 8, then the columns left to right the same
/// way, times 64, truncated to 16 bits. Traced and measured on 487 stacks
/// (every cell exact).
///
/// At 2x (`k`) the canvas, the place and the blur are twice as large, and the
/// cells aren't.
fn radiosity(flat: &[u8], width: usize, height: usize, k: usize) -> Vec<u8> {
    const CELL: usize = 32;
    let margin = 40 * k;
    let r = margin as isize;
    // The cubic's weights per pixel of a block of 8: Xcode's single-precision constants (1.7998005 / 8 and -1.2998005 / 8).
    const W8: [f32; 4] = [-0.162475064, 0.224975064, 0.224975064, -0.162475064];
    let (cw, ch) = (width + 2 * margin, height + 2 * margin);
    let top = height / 3;
    let gauss: Vec<f64> = (-r..=r).map(|d| (-(d * d) as f64 / (800 * k * k) as f64).exp()).collect();
    let total: f64 = gauss.iter().sum();
    let weights: Vec<i64> = gauss.iter().map(|g| (16384.0 * g / total).floor() as i64).collect();
    let blur = |src: &[u8], across: bool| -> Vec<u8> {
        let mut out = vec![0u8; cw * ch];
        for y in 0..ch as isize {
            for x in 0..cw as isize {
                let mut acc = 0i64;
                for d in -r..=r {
                    let (xx, yy) = if across { (x + d, y) } else { (x, y + d) };
                    if xx >= 0 && yy >= 0 && (xx as usize) < cw && (yy as usize) < ch {
                        acc += weights[(d + r) as usize] * src[yy as usize * cw + xx as usize] as i64;
                    }
                }
                out[y as usize * cw + x as usize] = ((acc + 8192) >> 14).min(255) as u8;
            }
        }
        out
    };
    let mut cells = vec![[0i16; 4]; (cw / CELL) * (ch / CELL)];
    for c in 0..4 {
        let mut canvas = vec![0u8; cw * ch];
        for y in top..height {
            for x in 0..width {
                canvas[(y - top + margin) * cw + x + margin] = flat[(y * width + x) * 4 + c];
            }
        }
        let blurred = blur(&blur(&canvas, true), false);
        for gy in 0..ch / CELL {
            for gx in 0..cw / CELL {
                // The rows, top to bottom, into one accumulator per column (vDSP_vsma: d = a * b + c, fused).
                let mut acc = [0f32; CELL];
                for y in 0..CELL {
                    let wy = W8[y / 8];
                    for (x, a) in acc.iter_mut().enumerate() {
                        *a = wy.mul_add(blurred[(gy * CELL + y) * cw + gx * CELL + x] as f32, *a);
                    }
                }
                // The columns, left to right, the same way; 64 to a level; truncated.
                let mut s = 0f32;
                for (x, a) in acc.iter().enumerate() {
                    s = W8[x / 8].mul_add(*a, s);
                }
                cells[gy * (cw / CELL) + gx][c] = (s * 64.0) as i16;
            }
        }
    }
    let mut body = Vec::new();
    body.extend((cw as u16).to_le_bytes());
    body.extend((ch as u16).to_le_bytes());
    body.extend((CELL as u32).to_le_bytes());
    body.extend(0.725_551_07f32.to_le_bytes());
    for cell in &cells {
        for v in cell {
            body.extend(v.to_le_bytes());
        }
    }
    let mut out = b"MLEC".to_vec();
    out.extend(0u32.to_le_bytes());
    out.extend(6u32.to_le_bytes());
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    out
}

/// A tvOS image stack, a layered app icon among them, `width` x `height`
/// points: its layers, their composite and its radiosity image at each scale.
pub fn tv(stacks: &[Stack], scales: &[u32], width: usize, height: usize) -> Result<Vec<Rendition>, String> {
    let stack = &stacks[0];
    if (width, height) != (400, 240) {
        return Err(format!("{}: tvOS app icons and image stacks other than 400x240 are not supported by this actool", stack.name));
    }
    let id = name_identifier(&stack.name);
    let mut renditions = Vec::new();
    let mut layers = Vec::new();
    let k = scales[0];
    for l in stack.layers.iter().rev() {
        let (w, h) = (l.image.width as u32 / k, l.image.height as u32 / k);
        layers.push(StackLayer { x: (width as u32).saturating_sub(w) / 2, y: (height as u32).saturating_sub(h) / 2, width: w, height: h, identifier: name_identifier(&l.facet) });
    }
    renditions.push(stack_rendition(stack, width as u32, height as u32, car::LAYOUT_LAYER_STACK, layers));
    for (stack, &k) in stacks.iter().zip(scales) {
        for (l, first) in stack.layers.iter().zip(&stacks[0].layers) {
            if (l.image.width * scales[0] as usize, l.image.height * scales[0] as usize) != (first.image.width * k as usize, first.image.height * k as usize) {
                return Err(format!("{}: a layer whose images' sizes aren't their scales' is not supported by this actool", l.filename));
            }
        }
        layer_images(stack, k, car::IDIOM_TV, &mut renditions)?;
        let (w, h) = (width * k as usize, height * k as usize);
        let flat = flatten(stack, w, h)?;
        renditions.push(flattened(stack, &flat, w, h, k, car::IDIOM_TV));
        renditions.push(Rendition {
            attrs: vec![(car::ATTR_SCALE, k as u16), (car::ATTR_IDIOM, car::IDIOM_TV), (car::ATTR_IDENTIFIER, id), (car::ATTR_ELEMENT, car::ELEMENT_ICON), (car::ATTR_PART, car::PART_RADIOSITY_IMAGE)],
            csi: car::stack_image_csi(&format!("ZZZZRadiosityImage-{k}.0.0"), w as u32 + 80 * k, h as u32 + 80 * k, k, &radiosity(&flat, w, h, k as usize)),
        });
    }
    Ok(renditions)
}

/// visionOS's distance texture of an opaque layer: each pixel centre's
/// distance to the image's edge.
fn distances(width: usize, height: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        for x in 0..width {
            let d = (x as f32 + 0.5).min(y as f32 + 0.5).min(width as f32 - 0.5 - x as f32).min(height as f32 - 0.5 - y as f32);
            out.extend(d.to_le_bytes());
        }
    }
    out
}

/// A visionOS solid image stack, its layers 1024 px square at 2x.
pub fn vision(stack: &Stack) -> Result<Vec<Rendition>, String> {
    const SIZE: usize = crate::directions::SIZE;
    for l in &stack.layers {
        if (l.image.width, l.image.height) != (SIZE, SIZE) {
            return Err(format!("{}: visionOS app icon layers other than 1024x1024 are not supported by this actool", l.filename));
        }
        if l.image.data.chunks_exact(4).any(|p| p[3] != 255) {
            return Err(format!("{}: translucent visionOS app icon layers are not supported by this actool", l.filename));
        }
    }
    let mut renditions = Vec::new();
    let layers = stack.layers.iter().rev().map(|l| StackLayer { x: 0, y: 0, width: SIZE as u32 / 2, height: SIZE as u32 / 2, identifier: name_identifier(&l.facet) }).collect();
    renditions.push(stack_rendition(stack, SIZE as u32 / 2, SIZE as u32 / 2, car::LAYOUT_SOLID_LAYER_STACK, layers));
    layer_images(stack, 2, car::IDIOM_VISION, &mut renditions)?;
    renditions.push(flattened(stack, &flatten(stack, SIZE, SIZE)?, SIZE, SIZE, 2, car::IDIOM_VISION));
    let textures = [(1u16, car::TEXTURE_R32_FLOAT, 4u32, distances(SIZE, SIZE)), (2, car::TEXTURE_RG8_SNORM, 2, crate::directions::opaque())];
    for l in &stack.layers {
        let lid = name_identifier(&l.facet);
        for (level, format, bytes, data) in &textures {
            let key = |part: Option<u16>| {
                let mut k = vec![(car::ATTR_SCALE, 2), (car::ATTR_IDIOM, car::IDIOM_VISION), (car::ATTR_DIMENSION1, *level), (car::ATTR_IDENTIFIER, lid), (car::ATTR_ELEMENT, car::ELEMENT_TEXTURE)];
                k.extend(part.map(|p| (car::ATTR_PART, p)));
                k
            };
            let image_key = [(car::ATTR_ELEMENT, car::ELEMENT_TEXTURE), (car::ATTR_PART, car::PART_STACK), (car::ATTR_DIMENSION1, *level), (car::ATTR_SCALE, 2), (car::ATTR_IDENTIFIER, lid), (car::ATTR_IDIOM, car::IDIOM_VISION)];
            renditions.push(Rendition { attrs: key(None), csi: car::texture_csi(&l.facet, SIZE as u32, SIZE as u32, *format, &image_key) });
            renditions.push(Rendition { attrs: key(Some(car::PART_STACK)), csi: car::texture_image_csi(&l.filename, SIZE as u32, SIZE as u32, 2, SIZE as u32 * bytes, data) });
        }
    }
    Ok(renditions)
}

#[cfg(test)]
mod tests {
    use super::radiosity;

    /// The cells of a radiosity image: 15 x 10 of 4 i16 (B, G, R, A).
    fn cells(image: &[u8]) -> Vec<[i16; 4]> {
        let body = &image[16..];
        (0..150).map(|i| { let at = 12 + 8 * i; [0, 1, 2, 3].map(|c| i16::from_le_bytes([body[at + 2 * c], body[at + 2 * c + 1]])) }).collect()
    }

    /// Xcode 27.2's interior cell of a flat 400x240 top layer of every red level (measured on 255 stacks):
    /// 64 times the blurred level, one less for 35 of them (the single-precision accumulation's rounding).
    #[test]
    fn flat_levels_are_xcodes() {
        const MEASURED: [i16; 255] = [64,128,191,256,320,383,448,512,576,640,704,767,832,896,960,1024,1088,1152,1216,1280,1344,1408,1472,1535,1600,1664,1728,1792,1856,1920,1984,2048,2112,2176,2240,2304,2367,2432,2496,2560,2624,2688,2752,2816,2880,2944,3007,3071,3136,3200,3264,3328,3392,3456,3520,3584,3648,3712,3776,3840,3904,3968,4032,4096,4160,4224,4288,4352,4416,4480,4543,4608,4672,4735,4800,4864,4927,4992,5056,5120,5184,5248,5312,5376,5440,5504,5568,5632,5696,5760,5824,5888,5951,6015,6079,6143,6208,6272,6336,6400,6464,6528,6591,6656,6719,6784,6848,6912,6976,7040,7104,7168,7232,7296,7360,7424,7488,7552,7616,7680,7744,7808,7872,7936,8000,8064,8128,8192,8255,8320,8384,8448,8512,8576,8640,8704,8768,8832,8896,8960,9024,9087,9151,9216,9280,9344,9407,9471,9535,9600,9664,9728,9792,9855,9919,9984,10048,10112,10176,10240,10304,10368,10432,10496,10560,10624,10688,10752,10816,10880,10944,11008,11072,11136,11200,11264,11328,11392,11456,11520,11584,11648,11712,11776,11839,11903,11967,12031,12095,12159,12224,12287,12351,12416,12480,12544,12608,12672,12736,12800,12864,12928,12992,13056,13120,13183,13248,13312,13375,13439,13439,13439,13504,13568,13632,13696,13760,13824,13888,13952,14016,14080,14144,14208,14272,14336,14400,14464,14528,14592,14656,14720,14784,14848,14912,14976,15040,15104,15168,15232,15296,15360,15424,15488,15552,15616,15680,15744,15808,15872,15935,16000,16064,16128,16192];
        // Every level of the one-less set's odd generators and their doubles, the blur's drop at 211, and some plain ones.
        for u in [1u8, 2, 3, 5, 6, 12, 24, 37, 47, 48, 64, 71, 77, 93, 96, 100, 103, 105, 127, 128, 129, 142, 149, 155, 185, 190, 192, 193, 200, 206, 209, 210, 211, 212, 230, 249, 255] {
            let want = &MEASURED[u as usize - 1];
            let flat: Vec<u8> = (0..400 * 240).flat_map(|_| [u.wrapping_mul(3), 255 - u, u, 255]).collect(); // premultiplied BGRA, as flatten() lays it out
            let cells = cells(&radiosity(&flat, 400, 240, 1));
            for gy in 3..5 {
                for gx in 3..12 {
                    assert_eq!(cells[gy * 15 + gx][2], *want, "level {u} cell {gy},{gx}");
                }
            }
        }
    }

    /// Xcode 27.2's red cells of a horizontal gradient (0 to 255 across 400 px): every one, including the
    /// whole-number cells it stores one less.
    #[test]
    fn gradient_cells_are_xcodes() {
        const MEASURED: [i16; 150] = [33,43,13,54,28,18,124,64,90,52,97,66,179,111,68,54,271,1118,2080,3000,3913,4854,5772,6701,7670,8604,9512,11062,8135,126,-52,309,1612,3041,4394,5765,7080,8583,9954,11278,12653,14053,16237,11903,249,-52,300,1559,2883,4192,5485,6804,8107,9426,10720,12027,13343,15459,11330,197,-52,300,1559,2883,4192,5485,6804,8107,9426,10720,12027,13343,15459,11330,197,-86,266,1564,2843,4140,5438,6803,7949,9270,10571,11890,13170,15408,11160,147,-107,21,451,773,1200,1569,1914,2312,2675,3042,3412,3794,4445,3183,48,0,-6,-81,-169,-237,-286,-414,-440,-484,-555,-648,-655,-892,-623,-57,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0];
        let flat: Vec<u8> = (0..240).flat_map(|_| (0..400).flat_map(|x| [100, (255 - x * 255 / 399) as u8, (x * 255 / 399) as u8, 255])).collect(); // BGRA
        let got: Vec<i16> = cells(&radiosity(&flat, 400, 240, 1)).iter().map(|c| c[2]).collect();
        assert_eq!(got, MEASURED.to_vec());
    }
}
