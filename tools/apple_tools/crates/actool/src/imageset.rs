//! Image sets of PNG and JPEG images: each PNG a `dmp2` rendition of its
//! scale, each JPEG stored as it is
//! (docs/clean-room/actool.md).

use crate::car::{self, Facet, Rendition};
use crate::{dmp2, image, read_json};

/// The renditions and facets of a catalog's image sets.
#[derive(Default)]
pub struct Compiled {
    pub facets: Vec<Facet>,
    pub renditions: Vec<Rendition>,
    /// The packing groups (scale, appearance, idiom, opaque, grey) with an
    /// image small enough to pack, packed or alone.
    pub packable: Vec<(u32, u16, car::Device, bool, bool)>,
    /// Whether a 3x image was left out (all but iOS).
    pub dropped_3x: bool,
}

impl Compiled {
    pub fn is_empty(&self) -> bool {
        self.facets.is_empty()
    }
}

/// Compiles image sets, by name, for iOS: PNG images at 1x, 2x or 3x (or
/// none, meaning 1x), universal or for the iPhone, iPad or CarPlay (with
/// `phone_and_pad` targeted; watch, Mac and TV images left out), for any
/// appearance or one of the colour sets', with an optional template
/// rendering intent.
/// Small images are packed into an atlas per scale; anything else is
/// refused.
/// An image's scale (1 without one) and appearance.
fn slot(dir: &std::path::Path, entry: &serde_json::Value) -> Result<Slot, String> {
    let scale = match entry["scale"].as_str() {
        None => 1,
        Some(s) => s.strip_suffix('x').and_then(|n| n.parse::<u32>().ok()).filter(|n| (1..=3).contains(n)).ok_or_else(|| format!("{}: scale {s} is not supported by this actool", dir.display()))?,
    };
    let appearance = crate::colorset::appearance(entry).ok_or_else(|| format!("{}: the appearances {} are not supported by this actool", dir.display(), entry["appearances"]))?;
    Ok((scale, appearance, direction(entry).unwrap_or(0)))
}

/// A scale, an appearance and a language direction.
type Slot = (u32, u16, u16);

/// A symbol's bitmap (crate::symbol), packed as image sets' images are but
/// apart from them, keyed by its deployment attribute.
#[derive(Clone)]
pub struct SymbolBitmap {
    pub scale: u32,
    pub identifier: u16,
    pub attrs: Vec<(u16, u16)>,
    pub deployment: u16,
    pub filename: String,
    pub image: image::Rgba,
}

/// A data set's image: its identifier, its pixels and its 16-bit ones
/// (crate::dataset::images).
pub type DataImage = (u16, image::Rgba, Option<Vec<u16>>);

/// Compiles image sets, with an app icon set's icons packed among their
/// opaque colour images (crate::iconset::compile_deferring), symbols' bitmaps
/// and data sets' images.
///
/// `mac`: for macOS, where a `mac` image takes its scale and appearance from
/// a universal one, and other idioms' are left out (eight probes).
/// `reserved`: atlases (scale, count) indexed before the catalog's, as a
/// macOS Icon Composer document's at 2x (one of the holdout's catalogs).
/// watchOS keeps only images without an appearance (two probes).
/// `relax_vector`: vector images (PDF, SVG) drawn by this actool rather
/// than refused (crate::vector).
#[allow(clippy::too_many_arguments)]
pub fn compile_all(
    sets: &[(String, std::path::PathBuf)],
    phone_and_pad: bool,
    platform: &str,
    reserved: &[(u32, usize)],
    relax_vector: bool,
    identifier: impl Fn(&str) -> u16,
    icons: Vec<crate::iconset::DeferredIcon>,
    symbols: Vec<SymbolBitmap>,
    data: Vec<DataImage>,
) -> Result<Compiled, String> {
    let mut out = Compiled::default();
    let mut images: Vec<SetImage> = Vec::new();
    read_sets(sets, phone_and_pad, platform, relax_vector, &identifier, &mut out, &mut images)?;
    // Drawn from a vector glyph (flag 4), as a vector image's bitmaps.
    for s in symbols {
        images.push(SetImage { scale: s.scale, appearance: 0, device: (0, 0), direction: 0, identifier: s.identifier, flags: 4, filename: s.filename, image: s.image, extended: None, slicing: None, whole: None, deployment: s.deployment, attrs: Some(s.attrs), unlinked: false });
    }
    for (identifier, image, extended) in data {
        images.push(SetImage { scale: 1, appearance: 0, device: (0, 0), direction: 0, identifier, flags: 0, filename: String::new(), image, extended, slicing: None, whole: None, deployment: 0, attrs: None, unlinked: true });
    }
    for icon in icons {
        images.push(SetImage { scale: icon.scale, appearance: 0, device: icon.device, direction: 0, identifier: icon.identifier, flags: 0, filename: icon.filename, image: icon.image, extended: None, slicing: None, whole: None, deployment: 0, attrs: Some(icon.attrs), unlinked: false });
    }
    // Per scale, appearance, idiom and subtype (each with atlases of its own, keyed
    // by them, an appearance's and an idiom's as many as the others'),
    // translucent colour, translucent grey, opaque colour and
    // opaque grey images (an atlas named for its opacity and greyness), then
    // the 16-bit renditions of colour images from wide-gamut profiles in
    // atlases of their own (gamut 1, indexed apart),
    // each largest area first (equal areas by identifier): images over 18,050 px² per scale
    // factor, or a group's only packable one, stored on their own, the rest
    // packed into an atlas, as app icons are. An atlas's dimension1 is its
    // index at its scale.
    let mut scales: Vec<(u32, u16, car::Device, u16)> = images.iter().map(|i| (i.scale, i.appearance, i.device, i.deployment)).collect();
    scales.sort();
    scales.dedup();
    for (scale, appearance, device, deployment) in scales {
        let mut planned: Vec<(usize, bool, bool, Vec<&SetImage>)> = Vec::new();
        for (gamut, opaque, gray) in [(0, false, false), (0, false, true), (0, true, false), (0, true, true), (1, false, false), (1, true, false)] {
            let mut group: Vec<&SetImage> = images
                .iter()
                .filter(|i| {
                    // A symbol's bitmaps pack as translucent grey ones, opaque
                    // or not (a probe of a rectangle filling its bitmap).
                    // And a vector image's as translucent ones (15 probes),
                    // though one stored alone is opaque if its pixels are.
                    let (o, g) = if i.deployment != 0 { (false, true) } else { (is_opaque(i) && !drawn(i), is_gray(i)) };
                    (i.scale, i.appearance, i.device, i.deployment) == (scale, appearance, device, deployment) && o == opaque && g == gray && (gamut == 0 || i.extended.is_some())
                })
                .collect();
            // Equal areas by identifier (12 probes of equal-area shapes), an
            // app icon's after the image sets' (26 probes, iOS and watchOS,
            // its identifier below theirs).
            // Symbols' equal areas by the attributes of their keys in the order
            // the platform's catalogs have them: macOS' by identifier, then the
            // smaller size first, others' by size, then identifier (64 catalogs
            // of up to seven symbols, half of them for each).
            let size = |i: &SetImage| i.attrs.as_ref().and_then(|a| a.iter().find(|x| x.0 == car::ATTR_DIMENSION2)).map_or(0, |x| x.1);
            let by_key = |i: &SetImage| if i.deployment != 0 && platform != "macosx" { (size(i), i.identifier) } else { (i.identifier, size(i)) };
            group.sort_by_key(|i| (std::cmp::Reverse(i.image.width * i.image.height), i.attrs.is_some() && i.deployment == 0, i.direction, by_key(i)));
            let cap = crate::stack::PACKING_AREA * scale as usize;
            let (standalone, packable): (Vec<&SetImage>, Vec<&SetImage>) = group.into_iter().partition(|i| i.image.width * i.image.height > cap);
            if gamut == 0 && !packable.is_empty() && deployment == 0 {
                out.packable.push((scale, appearance, device, opaque, gray));
            }
            let (standalone, packable) = if packable.len() < 2 { (standalone.into_iter().chain(packable).collect::<Vec<_>>(), Vec::new()) } else { (standalone, packable) };
            if !packable.is_empty() {
                if packable.windows(2).any(|w| w[0].image.width * w[0].image.height == w[1].image.width * w[1].image.height && w[0].identifier == w[1].identifier && w[0].direction == w[1].direction && w[0].deployment == 0) {
                    return Err(format!("image sets with equal identifiers and areas in one {scale}x atlas are not supported by this actool"));
                }
                // Atlases as Xcode splits them (docs/clean-room/actool.md,
                // "Packed images"; traced from its packer): each atlas takes
                // the images whose area stays below the cap, asks the packer
                // how many empty nodes it has, and if more images than that
                // remain packs them too: when that doesn't grow the atlas it
                // takes them and one more, else just one more (next-fit).
                // An icon set's icons are packed next-fit (two probes at 3x,
                // and 560 macOS catalogs), symbols as images are (190 catalogs).
                let mut at = 0;
                while at < packable.len() {
                    let rest = &packable[at..];
                    let blocks: Vec<(u32, u32)> = rest.iter().map(|i| (i.image.width as u32, i.image.height as u32)).collect();
                    let icons = rest.iter().any(|j| j.attrs.is_some() && j.deployment == 0);
                    let take = if icons { next_fit_take(&blocks, cap) } else { xcode_atlas_take(&blocks, cap) };
                    planned.push((gamut, opaque, gray, rest[..take].to_vec()));
                    at += take;
                }
            }
            if standalone.iter().any(|i| i.attrs.is_some() && i.deployment == 0) {
                return Err("an app icon packed with image sets but stored on its own is not supported by this actool".into());
            }
            let alone: Vec<&SetImage> = standalone.into_iter().filter(|i| !i.unlinked).collect();
            out.renditions.extend(crate::threads::map(&alone, |i| {
                // A bitmap drawn from a vector image (flag 4) isn't Xcode's
                // in relaxed mode: there the encoder may choose where Xcode's
                // choice isn't known.
                if gamut == 0 { crate::dmp2::tolerant(relax_vector && drawn(i), || standalone_rendition(i)) } else { standalone16(i) }
            })?);
        }
        // A scale's atlases (per gamut) take their dimension1 group by
        // group, each group's in the order of their indices in it as
        // decimal strings: the 11th of 19 is 2, the 3rd is 11 (a catalog of
        // 19 translucent ones), and grey ones come after all colour ones.
        for gamut in [0, 1] {
            let atlases: Vec<&(usize, bool, bool, Vec<&SetImage>)> = planned.iter().filter(|a| a.0 == gamut).collect();
            // An Icon Composer document's are translucent colour ones.
            let before: usize = if gamut == 0 && appearance == 0 && device == (0, 0) && deployment == 0 { reserved.iter().filter(|r| r.0 == scale).map(|r| r.1).sum() } else { 0 };
            let mut indices: Vec<u16> = Vec::new();
            let mut start = 0;
            for (opaque, gray) in [(false, false), (false, true), (true, false), (true, true)] {
                let first = if (opaque, gray) == (false, false) { before } else { 0 };
                let count = first + atlases.iter().filter(|a| (a.1, a.2) == (opaque, gray)).count();
                let mut names: Vec<String> = (0..count).map(|k| k.to_string()).collect();
                names.sort();
                indices.extend((first..count).map(|k| (start + names.iter().position(|n| *n == k.to_string()).unwrap()) as u16));
                start += count;
            }
            for (index, (_, opaque, gray, atlas)) in indices.into_iter().zip(atlases) {
                if gamut == 0 {
                    crate::dmp2::tolerant(relax_vector && atlas.iter().any(|i| drawn(i)), || pack(scale, (appearance, device, deployment), *opaque, *gray, index, atlas, &mut out.renditions))?;
                } else {
                    if deployment != 0 {
                        return Err("a symbol's 16-bit bitmap is not supported by this actool".into());
                    }
                    pack16(scale, (appearance, device), *opaque, index, atlas, &mut out.renditions)?;
                }
            }
        }
    }
    Ok(out)
}

/// The JPEG Xcode stores for an image set's JPEG, and its size: the file
/// without its comments, when it holds only what is established to be kept
/// as it is (JFIF, tables, frame, restart interval, scan, and the standard
/// sRGB profiles); other metadata Xcode passes through ImageIO, which writes
/// it back in its own form, and other profiles it converts.
fn stored_jpeg(j: &[u8]) -> Result<(Vec<u8>, u32, u32, u16), String> {
    const SRGB_PROFILE_LEN: usize = 3144;
    if !j.starts_with(&[0xff, 0xd8]) {
        return Err("not a JPEG".into());
    }
    let mut out = j[..2].to_vec();
    let mut size = None;
    let mut orientation = 1;
    // The metadata, which ImageIO writes back in its own order whatever the
    // file's: JFIF, Exif, the colour profile, Photoshop's, Adobe's (six
    // probes, two of the corpus's JPEGs), before the tables.
    let mut slots: [Option<Vec<u8>>; 5] = Default::default();
    let mut flushed = false;
    let mut seen = [false; 2];
    // Exif entries that XMP or IPTC properties map to, which must already
    // hold the same values.
    let mut merged: Merged = Vec::new();
    let mut entries: Vec<Entry> = Vec::new();
    let mut xmp = Xmp::default();
    // The IPTC record's datasets, when the file has a record or only its
    // digest, and whether the digest is another record's.
    let mut record: Option<(Vec<Dataset>, bool)> = None;
    let mut i = 2;
    loop {
        if i + 4 > j.len() || j[i] != 0xff {
            return Err("a JPEG this actool can't read".into());
        }
        let marker = j[i + 1];
        let len = u16::from_be_bytes([j[i + 2], j[i + 3]]) as usize;
        let segment = j.get(i..i + 2 + len).ok_or("a truncated JPEG")?;
        let metadata = (0xe0..=0xef).contains(&marker) || marker == 0xfe;
        if metadata && flushed {
            return Err("a JPEG with metadata after its tables is not supported by this actool".into());
        }
        // Two of one kind Xcode merges, or keeps the last, even when one has
        // no entries.
        let kind = [&b"Exif\0\0"[..], b"Photoshop 3.0\0"].iter().position(|k| segment.get(4..).is_some_and(|b| b.starts_with(k)));
        if let Some(k) = kind.filter(|_| metadata) {
            if std::mem::replace(&mut seen[k], true) {
                return Err("a JPEG with two segments of the same metadata is not supported by this actool".into());
            }
        }
        if !metadata && !flushed {
            flushed = true;
            for slot in slots.iter_mut() {
                if let Some(s) = slot.take() {
                    out.extend(s);
                }
            }
        }
        let mut fill = |k: usize, s: Vec<u8>| -> Result<(), String> {
            if slots[k].replace(s).is_some() {
                return Err("a JPEG with two segments of the same metadata is not supported by this actool".into());
            }
            Ok(())
        };
        match marker {
            // The scan and what follows it, as they are.
            0xda => {
                out.extend_from_slice(&j[i..]);
                break;
            }
            // Comments and Ducky (APP12) segments are dropped, Adobe (APP14)
            // segments kept, and these, established, as they are; others
            // are refused (ten probes, and the corpus's JPEGs).
            0xfe | 0xec => {}
            0xee if segment.get(4..9) == Some(b"Adobe") => fill(4, segment.to_vec())?,
            // XMP is dropped: its properties that ImageIO maps to Exif
            // entries must agree with them.
            0xe1 if segment.get(4..33) == Some(b"http://ns.adobe.com/xap/1.0/\0") => {
                let x = xmp_to_exif(&segment[33..])?;
                merged.extend(x.exif);
                xmp.main.extend(x.main);
                xmp.iptc.extend(x.iptc);
                xmp.created = xmp.created.or(x.created);
            }
            // Exif with no entries is dropped; other Exif ImageIO writes
            // back as `exif` gives it, its orientation recorded.
            0xe1 if segment.get(4..10) == Some(b"Exif\0\0") => match exif(&segment[10..]) {
                Some(Exif::Empty) => {}
                Some(Exif::Tiff(tiff, o, all)) => {
                    orientation = o;
                    entries = all;
                    let mut s = vec![0xff, 0xe1];
                    s.extend_from_slice(&((tiff.len() + 8) as u16).to_be_bytes());
                    s.extend_from_slice(b"Exif\0\0");
                    s.extend(tiff);
                    fill(1, s)?;
                }
                None => return Err("a JPEG with Exif entries other than those established (which Xcode rewrites) is not supported by this actool".into()),
            },
            // Photoshop's (APP13) of only an empty IPTC record and its
            // digest is dropped (one probe, one of the corpus's); other IPTC
            // is written back as `iptc` gives it.
            0xed if segment.get(4..18) == Some(b"Photoshop 3.0\0") && is_empty_iptc(&segment[18..]) => {
                record.get_or_insert_default();
            }
            0xed if segment.get(4..18) == Some(b"Photoshop 3.0\0") => {
                let (resources, needs, datasets, stale) = iptc(&segment[18..])?;
                merged.extend(needs);
                record = Some((datasets, stale));
                let mut s = vec![0xff, 0xed];
                s.extend_from_slice(&((resources.len() + 16) as u16).to_be_bytes());
                s.extend_from_slice(b"Photoshop 3.0\0");
                s.extend(resources);
                fill(3, s)?;
            }
            0xe0 if segment.get(4..9) == Some(b"JFIF\0") => fill(0, segment.to_vec())?,
            // Apple's sRGB profile, the ICC's black-scaled sRGB and
            // Facebook's compact sRGB "c2" (two of the corpus's JPEGs) are
            // kept as they are.
            0xe2 if segment.get(4..16) == Some(b"ICC_PROFILE\0") => {
                let profile = &segment[18..];
                let srgb = profile.len() == SRGB_PROFILE_LEN && profile.windows(17).any(|w| w == b"sRGB IEC61966-2.1");
                let known = matches!((profile.len(), fnv1a(profile)), (3048, 0x131b_e18b_256c_1005) | (524, 0xef9b_4700_d18b_5f9a));
                if !(srgb || known) || segment[16..18] != [1, 1] {
                    return Err("a JPEG with a colour profile other than sRGB's is not supported by this actool".into());
                }
                fill(2, segment.to_vec())?;
            }
            0xc0 | 0xc2 => {
                let h = u16::from_be_bytes([segment[5], segment[6]]) as u32;
                let w = u16::from_be_bytes([segment[7], segment[8]]) as u32;
                size = Some((w, h));
                out.extend_from_slice(segment);
            }
            0xc4 | 0xdb | 0xdd => out.extend_from_slice(segment),
            m => return Err(format!("a JPEG with marker {m:#04x} (metadata Xcode rewrites) is not supported by this actool")),
        }
        i += 2 + len;
    }
    for (tag, value) in merged {
        if !entries.iter().any(|e| e.0 == tag && e.3 == value) {
            return Err("a JPEG whose XMP or IPTC Xcode would merge into its Exif is not supported by this actool".into());
        }
    }
    // The description, software, date and artist are in the Exif's main IFD
    // only beside another entry of it than the copyright: XMP's creator tool,
    // software and modification date join it there, and without one ImageIO
    // drops the file's own (docs/clean-room/actool.md).
    let dependent = [0x10e, 0x131, 0x132, 0x13b];
    if entries.iter().any(|e| e.0 < 0x8000 && !dependent.contains(&e.0)) {
        if xmp.main.iter().any(|tag| !entries.iter().any(|e| e.0 == *tag)) {
            return Err("a JPEG whose XMP has a creator tool or modification date that Xcode would add to its Exif is not supported by this actool".into());
        }
    } else if entries.iter().any(|e| dependent.contains(&e.0)) {
        return Err("a JPEG with a description, software, date or artist as the only entries of its Exif's main IFD, which Xcode drops, is not supported by this actool".into());
    }
    if let Some((datasets, stale)) = record {
        let holds = |id: u8, value: &[u8]| datasets.iter().any(|d| d.0 == (2, id) && d.1 == value);
        // XMP's city, credit, headline and reference join the record, unless
        // its digest is another's; a headline doesn't replace the record's.
        let joins = |(id, value): &(u8, String)| !holds(*id, value.as_bytes()) && !(*id == 105 && datasets.iter().any(|d| d.0 == (2, 105)));
        // Exif's description, artist, copyright and dates join it always.
        let text = |e: &Entry| String::from_utf8_lossy(&e.3).trim_end_matches('\0').to_string();
        let digits = |t: &str| t.bytes().filter(u8::is_ascii_digit).map(char::from).collect::<String>();
        let exif_joins = |e: &Entry| match e.0 {
            0x10e => !holds(120, text(e).as_bytes()),
            // Artists in one entry become several bylines.
            0x13b => !holds(80, text(e).as_bytes()) || text(e).contains("; "),
            0x8298 => !holds(116, text(e).as_bytes()),
            0x9003 | 0x9004 => {
                let (date, time) = if e.0 == 0x9003 { (55, 60) } else { (62, 63) };
                let t = digits(&text(e));
                !(holds(date, &t.as_bytes()[..8]) && datasets.iter().any(|d| d.0 == (2, time) && d.1.starts_with(&t.as_bytes()[8..])))
            }
            _ => false,
        };
        // XMP's time, with its zone or without one, replaces the record's.
        let other_time = xmp.created.is_some_and(|t| datasets.iter().any(|d| d.0 == (2, 63) && d.1 != t.as_bytes()));
        if (!stale && (xmp.iptc.iter().any(joins) || other_time)) || entries.iter().any(exif_joins) {
            return Err("a JPEG whose XMP or Exif Xcode would merge into its IPTC record is not supported by this actool".into());
        }
    }
    let (w, h) = size.ok_or("a JPEG without a frame")?;
    Ok((out, w, h, orientation))
}

/// Exif entries, as tag and value, that XMP or IPTC properties map to.
type Merged = Vec<(u16, Vec<u8>)>;

/// An IPTC dataset: its record and number, and its value.
type Dataset = ((u8, u8), Vec<u8>);

/// Where an XMP packet's properties go.
#[derive(Default)]
struct Xmp {
    /// The Exif entries they map to, whatever the file's Exif.
    exif: Merged,
    /// The entries they map to when the Exif's main IFD has any.
    main: Vec<u16>,
    /// The datasets of the second part of an IPTC record they map to, when
    /// the file has a record.
    iptc: Vec<(u8, String)>,
    /// The creation time as a record has it, with its zone.
    created: Option<String>,
}

/// 64-bit FNV-1a, to recognise a colour profile.
fn fnv1a(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf2_9ce4_8422_2325, |h, &x| (h ^ x as u64).wrapping_mul(0x0100_0000_01b3))
}

/// The Exif entries an XMP packet's properties map to, as ImageIO maps them
/// (about 20 probes): `xmp:CreateDate` to DateTimeDigitized,
/// `tiff:Orientation` to the orientation and `exif:PixelXDimension` to the
/// pixel width. The creator tool, software and modification date map to its
/// main IFD's entries when it has any, and Photoshop's transmission
/// reference, headline, city and credit to an IPTC record's datasets. These
/// properties are dropped: the metadata date, the document and instance ids
/// and derivation, the format, and Photoshop's colour mode and profile name.
/// Others are refused.
fn xmp_to_exif(packet: &[u8]) -> Result<Xmp, String> {
    let unsupported = || "a JPEG with XMP properties this actool hasn't established (which Xcode may turn into Exif and IPTC) is not supported by this actool".to_string();
    let text = std::str::from_utf8(packet).map_err(|_| unsupported())?;
    let (Some(a), Some(b)) = (text.find("<x:xmpmeta"), text.find("</x:xmpmeta>")) else {
        return Err(unsupported());
    };
    let doc = roxmltree::Document::parse(&text[a..b + 12]).map_err(|_| unsupported())?;
    const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
    const XMP: &str = "http://ns.adobe.com/xap/1.0/";
    const MM: &str = "http://ns.adobe.com/xap/1.0/mm/";
    const DC: &str = "http://purl.org/dc/elements/1.1/";
    const PS: &str = "http://ns.adobe.com/photoshop/1.0/";
    const TIFF: &str = "http://ns.adobe.com/tiff/1.0/";
    const EXIF: &str = "http://ns.adobe.com/exif/1.0/";
    let dropped = [
        (XMP, "MetadataDate"),
        (MM, "DocumentID"),
        (MM, "InstanceID"),
        (MM, "DerivedFrom"),
        (DC, "format"),
        (PS, "ColorMode"),
        (PS, "ICCProfile"),
    ];
    let main = [(XMP, "CreatorTool", 0x131), (TIFF, "Software", 0x131), (XMP, "ModifyDate", 0x132)];
    let iptc = [(PS, "City", 90), (PS, "TransmissionReference", 103), (PS, "Headline", 105), (PS, "Credit", 110)];
    let mut out = Xmp::default();
    for d in doc.descendants().filter(|d| d.tag_name().namespace() == Some(RDF) && d.tag_name().name() == "Description") {
        let attributes = d.attributes().filter(|a| a.namespace() != Some(RDF)).map(|a| (a.namespace().unwrap_or(""), a.name(), Some(a.value())));
        let children = d.children().filter(|c| c.is_element()).map(|c| (c.tag_name().namespace().unwrap_or(""), c.tag_name().name(), c.text()));
        for (ns, name, value) in attributes.chain(children) {
            if dropped.contains(&(ns, name)) {
                continue;
            }
            if let Some(m) = main.iter().find(|m| (m.0, m.1) == (ns, name)) {
                // A date's fraction of a second goes to the Exif by itself.
                if m.2 == 0x132 && value.is_none_or(|v| v.contains('.')) {
                    return Err("a JPEG whose XMP has a modification date with a fraction of a second is not supported by this actool".into());
                }
                out.main.push(m.2);
                continue;
            }
            if let Some(m) = iptc.iter().find(|m| (m.0, m.1) == (ns, name)) {
                out.iptc.push((m.2, value.unwrap_or("").to_string()));
                continue;
            }
            let value = value.map(str::trim).ok_or_else(unsupported)?;
            if (ns, name) == (XMP, "CreateDate") {
                out.created = value.get(11..).map(|t| t.replace(':', "").replace('Z', "+0000"));
            }
            out.exif.push(match (ns, name) {
                (XMP, "CreateDate") => (0x9004, xmp_date(value).ok_or_else(unsupported)?),
                (TIFF, "Orientation") => (0x112, value.parse::<u16>().map_err(|_| unsupported())?.to_be_bytes().to_vec()),
                (EXIF, "PixelXDimension") => (0xa002, value.parse::<u32>().map_err(|_| unsupported())?.to_be_bytes().to_vec()),
                _ => return Err(unsupported()),
            });
        }
    }
    Ok(out)
}

/// An XMP date with seconds (`2009-10-09T21:31:03`, any time zone) as an
/// Exif one, its NUL included; the zone is dropped (a probe).
fn xmp_date(v: &str) -> Option<Vec<u8>> {
    let b = v.as_bytes();
    let digits = |r: std::ops::Range<usize>| b.get(r).is_some_and(|d| d.iter().all(u8::is_ascii_digit));
    let ok = digits(0..4)
        && b.get(4) == Some(&b'-')
        && digits(5..7)
        && b.get(7) == Some(&b'-')
        && digits(8..10)
        && b.get(10) == Some(&b'T')
        && digits(11..13)
        && b.get(13) == Some(&b':')
        && digits(14..16)
        && b.get(16) == Some(&b':')
        && digits(17..19);
    let zone = &v[19.min(v.len())..];
    let zone_ok = zone.is_empty() || zone == "Z" || (zone.len() == 6 && (zone.starts_with('+') || zone.starts_with('-')) && zone.as_bytes()[3] == b':');
    if !ok || !zone_ok {
        return None;
    }
    Some(format!("{}:{}:{} {}\0", &v[0..4], &v[5..7], &v[8..10], &v[11..19]).into_bytes())
}

/// The datasets of an IPTC record's second part that ImageIO writes back as
/// they are, each alone (all 255 tried). It leaves out those it doesn't know,
/// and turns the creation dates and times into Exif.
const KEPT_DATASETS: [u8; 35] = [
    4, 5, 7, 10, 12, 15, 20, 22, 25, 26, 27, 40, 42, 45, 47, 50, 65, 70, 80, 85, 90, 92, 95, 100, 101, 103, 105, 110, 115, 116, 120, 122, 130, 131, 135,
];

/// Photoshop image resources as ImageIO writes them back (about 15 probes,
/// two of the corpus's JPEGs): the IPTC record (0x404) rewritten, its
/// character set UTF-8 and record version 2 first, then the other datasets;
/// its digest (0x425), when there is one, the MD5 of the new record. Other
/// datasets are taken one, or two in an order established ({2:103, 2:40},
/// {2:62, 2:63}); a record of one dataset and no header, which ImageIO
/// keeps beside a rewritten one, and other resources are refused. Also the
/// Exif entries the record's date and time map to, the record's datasets
/// and whether its digest is another record's.
fn iptc(resources: &[u8]) -> Result<(Vec<u8>, Merged, Vec<Dataset>, bool), String> {
    let unsupported = |what: &str| format!("a JPEG with {what} (which Xcode rewrites) is not supported by this actool");
    let mut i = 0;
    let mut record = None;
    let mut digest: Option<&[u8]> = None;
    while i < resources.len() {
        let r = resources.get(i..i + 12).ok_or_else(|| unsupported("Photoshop resources this actool can't read"))?;
        if &r[..4] != b"8BIM" || r[6..8] != [0, 0] {
            return Err(unsupported("Photoshop resources this actool can't read"));
        }
        let len = u32::from_be_bytes([r[8], r[9], r[10], r[11]]) as usize;
        let data = resources.get(i + 12..i + 12 + len).ok_or_else(|| unsupported("Photoshop resources this actool can't read"))?;
        match u16::from_be_bytes([r[4], r[5]]) {
            0x404 if record.is_none() && digest.is_none() => record = Some(data),
            0x425 if record.is_some() && digest.is_none() && len == 16 => digest = Some(data),
            _ => return Err(unsupported("Photoshop resources other than an IPTC record and its digest")),
        }
        i += 12 + len + len % 2;
    }
    let record = record.ok_or_else(|| unsupported("Photoshop resources without an IPTC record"))?;
    let mut datasets = Vec::new();
    let mut k = 0;
    while k < record.len() {
        let d = record
            .get(k..k + 5)
            .filter(|d| d[0] == 0x1c && d[3] & 0x80 == 0)
            .ok_or_else(|| unsupported("an IPTC record this actool can't read"))?;
        let len = u16::from_be_bytes([d[3], d[4]]) as usize;
        let value = record.get(k + 5..k + 5 + len).ok_or_else(|| unsupported("an IPTC record this actool can't read"))?;
        datasets.push(((d[1], d[2]), value));
        k += 5 + len;
    }
    let header = datasets.iter().filter(|d| [(1, 90), (2, 0)].contains(&d.0)).count();
    let others: Vec<_> = datasets.iter().filter(|d| ![(1, 90), (2, 0)].contains(&d.0)).collect();
    let mut ids: Vec<(u8, u8)> = others.iter().map(|d| d.0).collect();
    ids.sort();
    let order: Vec<(u8, u8)> = match ids.as_slice() {
        [one] if header > 0 && one.0 == 2 && KEPT_DATASETS.contains(&one.1) => vec![*one],
        [(2, 40), (2, 103)] => vec![(2, 103), (2, 40)],
        [(2, 62), (2, 63)] => vec![(2, 62), (2, 63)],
        _ => return Err(unsupported("IPTC datasets whose order this actool hasn't established")),
    };
    // A value that isn't ASCII might be transcoded from another character
    // set.
    if datasets.iter().any(|d| d.0 != (1, 90) && d.0 != (2, 0) && !d.1.is_ascii()) {
        return Err(unsupported("IPTC text other than ASCII"));
    }
    // ImageIO ends a value at a NUL, and splits these.
    if others.iter().any(|d| d.1.contains(&0) || [(2, 4), (2, 85), (2, 122)].contains(&d.0) && d.1.windows(2).any(|w| w == b"; ")) {
        return Err(unsupported("IPTC text with a NUL, or a genre, job title or caption writer with a semicolon"));
    }
    let mut new = b"\x1c\x01\x5a\x00\x03\x1b\x25\x47\x1c\x02\x00\x00\x02\x00\x02".to_vec();
    for id in &order {
        let value = others.iter().find(|d| d.0 == *id).unwrap().1;
        new.extend_from_slice(&[0x1c, id.0, id.1]);
        new.extend_from_slice(&(value.len() as u16).to_be_bytes());
        new.extend_from_slice(value);
    }
    let mut out = b"8BIM\x04\x04\0\0".to_vec();
    out.extend_from_slice(&(new.len() as u32).to_be_bytes());
    out.extend_from_slice(&new);
    if digest.is_some() {
        out.extend_from_slice(b"8BIM\x04\x25\0\0\0\0\0\x10");
        out.extend_from_slice(&crate::md5::digest(&new));
    }
    // An odd record's padding comes after the digest, not before it (76
    // records of one and two datasets with one, 76 without).
    if new.len() % 2 == 1 {
        out.push(0);
    }
    let mut needs = Vec::new();
    // The byline, copyright and caption are the Exif's artist, copyright and
    // description (a probe of each).
    for (dataset, tag) in [(80, 0x13b), (116, 0x8298), (120, 0x10e)] {
        if let Some((_, value)) = others.iter().find(|d| d.0 == (2, dataset)) {
            needs.push((tag, [value, &b"\0"[..]].concat()));
        }
    }
    // Its date created and time created are DateTimeDigitized (two probes).
    if ids.contains(&(2, 62)) {
        let date = others.iter().find(|d| d.0 == (2, 62)).unwrap().1;
        let time = others.iter().find(|d| d.0 == (2, 63)).unwrap().1;
        let ok = date.len() == 8 && date.is_ascii() && time.len() >= 6 && time.is_ascii();
        if !ok {
            return Err(unsupported("an IPTC date this actool can't read"));
        }
        let (d, t) = (std::str::from_utf8(date).unwrap(), std::str::from_utf8(time).unwrap());
        needs.push((0x9004, format!("{}:{}:{} {}:{}:{}\0", &d[..4], &d[4..6], &d[6..8], &t[..2], &t[2..4], &t[4..6]).into_bytes()));
    }
    let stale = digest.is_some_and(|d| d != crate::md5::digest(record));
    let datasets = datasets.into_iter().map(|(id, v)| (id, v.to_vec())).collect();
    Ok((out, needs, datasets, stale))
}

/// An IFD entry: tag, type, count and its value's bytes.
type Entry = (u16, u16, u32, Vec<u8>);

enum Exif {
    Empty,
    /// The TIFF as ImageIO writes it back, the orientation, and its entries
    /// (not the Exif IFD's pointer).
    Tiff(Vec<u8>, u16, Vec<Entry>),
}

/// An Exif TIFF as Xcode stores it: none if it has no entries, else as
/// ImageIO writes it back (docs/clean-room/actool.md): big-endian, IFD0 at
/// 8 then its values, the Exif IFD then its values, entries by tag, values
/// of more than four bytes after their IFD in its order, padded to even.
/// Only the entries probed are taken: the orientation, resolutions and
/// their unit, YCbCr positioning (dropped), and the Exif IFD's versions,
/// components, user comment, colour space and pixel dimensions (as LONGs);
/// rationals only where ImageIO's conversion keeps them exact. Others, and
/// a second IFD, are refused.
fn exif(tiff: &[u8]) -> Option<Exif> {
    let be = match tiff.get(..4)? {
        b"MM\0\x2a" => true,
        b"II\x2a\0" => false,
        _ => return None,
    };
    let u16_at = |o: usize| -> Option<u16> {
        let b = tiff.get(o..o + 2)?;
        Some(if be { u16::from_be_bytes([b[0], b[1]]) } else { u16::from_le_bytes([b[0], b[1]]) })
    };
    let u32_at = |o: usize| -> Option<u32> {
        let b = tiff.get(o..o + 4)?;
        Some(if be { u32::from_be_bytes([b[0], b[1], b[2], b[3]]) } else { u32::from_le_bytes([b[0], b[1], b[2], b[3]]) })
    };
    // An IFD's entries, their values' bytes in the file's order.
    let read = |at: usize| -> Option<Vec<Entry>> {
        let n = u16_at(at)? as usize;
        if u32_at(at + 2 + 12 * n)? != 0 {
            return None;
        }
        (0..n)
            .map(|k| {
                let e = at + 2 + 12 * k;
                let (tag, typ, count) = (u16_at(e)?, u16_at(e + 2)?, u32_at(e + 4)?);
                let size = match typ {
                    2 => 1,
                    3 => 2,
                    4 => 4,
                    5 => 8,
                    7 => 1,
                    _ => return None,
                } * count as usize;
                let at = if size <= 4 { e + 8 } else { u32_at(e + 8)? as usize };
                Some((tag, typ, count, tiff.get(at..at + size)?.to_vec()))
            })
            .collect()
    };
    let short = |v: &[u8]| if be { u16::from_be_bytes([v[0], v[1]]) } else { u16::from_le_bytes([v[0], v[1]]) };
    let long = |v: &[u8]| if be { u32::from_be_bytes([v[0], v[1], v[2], v[3]]) } else { u32::from_le_bytes([v[0], v[1], v[2], v[3]]) };
    let ifd0 = read(u32_at(4)? as usize)?;
    if ifd0.is_empty() {
        return Some(Exif::Empty);
    }
    let mut orientation = 1;
    let (mut first, mut second) = (Vec::new(), Vec::new());
    let mut exif_ifd = None;
    for (tag, typ, count, v) in ifd0 {
        match (tag, typ, count) {
            (0x112, 3, 1) => {
                orientation = short(&v);
                if !(1..=8).contains(&orientation) {
                    return None;
                }
                first.push((tag, 3, 1, orientation.to_be_bytes().to_vec()));
            }
            (0x128, 3, 1) => first.push((tag, 3, 1, short(&v).to_be_bytes().to_vec())),
            (0x11a | 0x11b, 5, 1) => first.push((tag, 5, 1, kept_rational(long(&v[..4]), long(&v[4..]))?)),
            (0x213, 3, 1) => {}
            (0x10e | 0x10f | 0x110 | 0x131 | 0x13b | 0x8298, 2, _) => first.push(ascii(tag, &v, false)?),
            (0x132, 2, _) => first.push(ascii(tag, &v, true)?),
            (0x8769, 4, 1) => exif_ifd = Some(long(&v) as usize),
            _ => return None,
        }
    }
    if let Some(at) = exif_ifd {
        for (tag, typ, count, v) in read(at)? {
            match (tag, typ, count) {
                (0x9000 | 0xa000 | 0x9101, 7, 4) => second.push((tag, 7, count, v)),
                // ImageIO drops a user comment without text or a character
                // code, and turns a Unicode one into ASCII (nine probes).
                (0x9286, 7, _) if v.is_ascii() && v.starts_with(b"ASCII\0\0\0") && v.get(8).is_some_and(|&c| c != 0) => second.push((tag, 7, count, v)),
                (0xa001, 3, 1) => second.push((tag, 3, 1, short(&v).to_be_bytes().to_vec())),
                (0x9003 | 0x9004, 2, _) => second.push(ascii(tag, &v, true)?),
                (0xa002 | 0xa003, 3, 1) => second.push((tag, 4, 1, u32::from(short(&v)).to_be_bytes().to_vec())),
                (0xa002 | 0xa003, 4, 1) => second.push((tag, 4, 1, long(&v).to_be_bytes().to_vec())),
                _ => return None,
            }
        }
        if second.is_empty() {
            return None;
        }
    }
    if first.is_empty() && second.is_empty() {
        return None;
    }
    first.sort_by_key(|e| e.0);
    second.sort_by_key(|e| e.0);
    let all: Vec<Entry> = first.iter().chain(&second).cloned().collect();
    let mut out = b"MM\0\x2a\0\0\0\x08".to_vec();
    let exif_at = 8 + ifd_len(&first, !second.is_empty());
    if !second.is_empty() {
        first.push((0x8769, 4, 1, (exif_at as u32).to_be_bytes().to_vec()));
        first.sort_by_key(|e| e.0);
    }
    write_ifd(&mut out, &first);
    if !second.is_empty() {
        write_ifd(&mut out, &second);
    }
    Some(Exif::Tiff(out, orientation, all))
}

/// An ASCII entry as ImageIO writes it back: its text to the first NUL, and
/// one NUL (`D90\0\0\0` is `D90\0`; two probes). Only NULs may follow the
/// text, which isn't empty; a date must be one (ImageIO drops `ab`, a probe).
fn ascii(tag: u16, v: &[u8], date: bool) -> Option<Entry> {
    let end = v.iter().position(|&b| b == 0)?;
    if end == 0 || v[end..].iter().any(|&b| b != 0) || !v[..end].is_ascii() {
        return None;
    }
    let text = &v[..end];
    let is_date = text.len() == 19
        && text.iter().enumerate().all(|(k, &c)| match k {
            4 | 7 | 13 | 16 => c == b':',
            10 => c == b' ',
            _ => c.is_ascii_digit(),
        });
    if date && !is_date {
        return None;
    }
    let mut value = text.to_vec();
    value.push(0);
    Some((tag, 2, value.len() as u32, value))
}

/// The length of an IFD and its values as `write_ifd` writes it, counting
/// an Exif pointer still to be added.
fn ifd_len(entries: &[Entry], pointer: bool) -> usize {
    let n = entries.len() + pointer as usize;
    2 + 12 * n + 4 + entries.iter().filter(|e| e.3.len() > 4).map(|e| e.3.len().div_ceil(2) * 2).sum::<usize>()
}

/// Appends an IFD of big-endian `entries` at the end of `out`, its values
/// of more than four bytes after it.
fn write_ifd(out: &mut Vec<u8>, entries: &[Entry]) {
    let mut data_at = out.len() + 2 + 12 * entries.len() + 4;
    let mut data = Vec::new();
    out.extend_from_slice(&(entries.len() as u16).to_be_bytes());
    for (tag, typ, count, v) in entries {
        out.extend_from_slice(&tag.to_be_bytes());
        out.extend_from_slice(&typ.to_be_bytes());
        out.extend_from_slice(&count.to_be_bytes());
        if v.len() <= 4 {
            let mut inline = v.clone();
            inline.resize(4, 0);
            out.extend_from_slice(&inline);
        } else {
            out.extend_from_slice(&(data_at as u32).to_be_bytes());
            data.extend_from_slice(v);
            if v.len() % 2 == 1 {
                data.push(0);
            }
            data_at += v.len().div_ceil(2) * 2;
        }
    }
    out.extend_from_slice(&[0; 4]);
    out.extend(data);
}

/// A rational as ImageIO writes it back, big-endian, where that is
/// established: ImageIO takes its value and finds a fraction for it again
/// (123456789/1000000 becomes 1355679/10981, a continued fraction's
/// convergent within 1e-9), so only rationals whose continued fraction's
/// earlier convergents are all far from the value (more than 1e-6) are
/// taken, which it writes in lowest terms (25400/1000 as 127/5, seven
/// probes). Zero denominators (0/1 for 72/0) and terms past a signed
/// 32-bit integer (4294967295/2 is 2147483647/1) are not.
fn kept_rational(num: u32, den: u32) -> Option<Vec<u8>> {
    if den == 0 || num > i32::MAX as u32 || den > i32::MAX as u32 {
        return None;
    }
    let (mut a, mut b) = (u64::from(num), u64::from(den));
    let g = {
        let (mut x, mut y) = (a, b);
        while y != 0 {
            (x, y) = (y, x % y);
        }
        x.max(1)
    };
    let value = num as f64 / den as f64;
    // The continued fraction's convergents before the fraction itself.
    let (mut h, mut h1, mut k, mut k1) = (1u64, 0u64, 0u64, 1u64);
    while b != 0 {
        let q = a / b;
        (a, b) = (b, a % b);
        (h, h1) = (q * h + h1, h);
        (k, k1) = (q * k + k1, k);
        if b != 0 && (h as f64 / k as f64 - value).abs() <= 1e-6 {
            return None;
        }
    }
    let (n, d) = (num as u64 / g, den as u64 / g);
    let mut out = (n as u32).to_be_bytes().to_vec();
    out.extend_from_slice(&(d as u32).to_be_bytes());
    Some(out)
}

/// Photoshop image resources of only an empty IPTC record (0x404), its
/// digest (0x425), or both.
fn is_empty_iptc(resources: &[u8]) -> bool {
    let mut i = 0;
    let mut ids = Vec::new();
    while i < resources.len() {
        let Some(r) = resources.get(i..i + 12) else { return false };
        if &r[..4] != b"8BIM" || r[6..8] != [0, 0] {
            return false;
        }
        let len = u32::from_be_bytes([r[8], r[9], r[10], r[11]]) as usize;
        let id = u16::from_be_bytes([r[4], r[5]]);
        if id == 0x404 && len != 0 {
            return false;
        }
        ids.push(id);
        i += 12 + len + len % 2;
    }
    !ids.is_empty() && ids.iter().all(|id| [0x404, 0x425].contains(id))
}

/// A resizable image's image, cropped to its caps and centre, and its
/// slicing: the slices of a three-part image left to right or top to
/// bottom, of a nine-part one by rows from the top, their y from the
/// bottom; layout 20 for three parts across, 23 down and 30 for nine, one
/// more when the centre stretches rather than tiles (16 probes). Cap insets
/// and the centre's size are in pixels.
fn resizing(r: &serde_json::Value, img: &image::Rgba) -> Result<(image::Rgba, car::Slicing), String> {
    let unsupported = || format!("the resizing {r} is not supported by this actool");
    let o = r.as_object().ok_or_else(unsupported)?;
    // An older catalog's `capInsets` is read as `cap-insets` (eight probes);
    // both at once isn't supported.
    let insets_key = if o.contains_key("capInsets") { "capInsets" } else { "cap-insets" };
    if o.keys().any(|k| !["mode", "center", insets_key].contains(&k.as_str())) {
        return Err(unsupported());
    }
    let (across, down, base) = match r["mode"].as_str() {
        Some("3-part-horizontal") => (true, false, 20),
        Some("3-part-vertical") => (false, true, 23),
        Some("9-part") => (true, true, 30),
        _ => return Err(unsupported()),
    };
    let center = r["center"].as_object().ok_or_else(unsupported)?;
    let stretch = match center.get("mode").and_then(|m| m.as_str()) {
        Some("tile") => 0,
        Some("stretch") => 1,
        _ => return Err(unsupported()),
    };
    let insets = r[insets_key].as_object().ok_or_else(unsupported)?;
    let size = |v: Option<&serde_json::Value>| v.and_then(|v| v.as_u64()).map(|v| v as usize).ok_or_else(unsupported);
    let (mut wanted_center, mut wanted_insets) = (vec!["mode"], vec![]);
    let (l, cw, rr) = if across {
        wanted_center.push("width");
        wanted_insets.extend(["left", "right"]);
        (size(insets.get("left"))?, size(center.get("width"))?, size(insets.get("right"))?)
    } else {
        (0, img.width, 0)
    };
    let (t, ch, b) = if down {
        wanted_center.push("height");
        wanted_insets.extend(["top", "bottom"]);
        (size(insets.get("top"))?, size(center.get("height"))?, size(insets.get("bottom"))?)
    } else {
        (0, img.height, 0)
    };
    if center.keys().any(|k| !wanted_center.contains(&k.as_str())) || insets.keys().any(|k| !wanted_insets.contains(&k.as_str())) {
        return Err(unsupported());
    }
    if cw == 0 || ch == 0 || l + cw + rr > img.width || t + ch + b > img.height {
        return Err(format!("the resizing {r} doesn't fit its {}x{} image", img.width, img.height));
    }
    // Columns and rows kept: the caps and the centre after the first cap.
    let columns: Vec<usize> = (0..l + cw).chain(img.width - rr..img.width).collect();
    let rows: Vec<usize> = (0..t + ch).chain(img.height - b..img.height).collect();
    let mut data = Vec::with_capacity(columns.len() * rows.len() * 4);
    for &y in &rows {
        for &x in &columns {
            let p = (y * img.width + x) * 4;
            data.extend_from_slice(&img.data[p..p + 4]);
        }
    }
    let cropped = image::Rgba { width: columns.len(), height: rows.len(), data };
    let (w, h) = (cropped.width as u32, cropped.height as u32);
    let xs: Vec<(u32, u32)> = if across { vec![(0, l as u32), (l as u32, cw as u32), ((l + cw) as u32, rr as u32)] } else { vec![(0, w)] };
    let ys: Vec<(u32, u32)> = if down { vec![((b + ch) as u32, t as u32), (b as u32, ch as u32), (0, b as u32)] } else { vec![(0, h)] };
    let slices = ys.iter().flat_map(|&(y, sh)| xs.iter().map(move |&(x, sw)| [x, y, sw, sh])).collect();
    Ok((cropped, car::Slicing { layout: base + stretch, slices }))
}

struct SetImage {
    scale: u32,
    /// Its appearance's value (0 for any).
    appearance: u16,
    /// Its idiom's and subtype's (0 for universal and any).
    device: car::Device,
    /// The language direction's value (0 for any).
    direction: u16,
    identifier: u16,
    flags: u32,
    filename: String,
    image: image::Rgba,
    /// The 16-bit rendition's pixels, for a wide-gamut profile's colours
    /// outside sRGB: premultiplied half floats, RGBA.
    extended: Option<Vec<u16>>,
    /// A resizable image's slicing.
    slicing: Option<car::Slicing>,
    /// Whether a resizable image is opaque and grey as it was before its
    /// slices were cut out, which Xcode stores and packs it by (48 probes).
    whole: Option<(bool, bool)>,
    /// A symbol's bitmaps' deployment attribute (its atlases' key too; 0
    /// for every other image), packed apart from other images.
    deployment: u16,
    /// An app icon's own key, for an icon packed with image sets' images
    /// (crate::iconset::DeferredIcon).
    attrs: Option<Vec<(u16, u16)>>,
    /// A data set's image: packed, without a rendition or link of its own.
    unlinked: bool,
}

/// A Messages extension's sticker icon set (`.stickersiconset`) that
/// `--app-icon` names: from iOS 14 Xcode keeps only its 1024x768 App Store
/// image, as an image of the `marketing` idiom on its own (two probes, three
/// of the corpus's). A set naming no files compiles to nothing. A catalog
/// of only a sticker icon (and data) has no appearance table.
pub fn sticker_icon(name: &str, dir: &std::path::Path, id: u16) -> Result<Option<Compiled>, String> {
    let contents = read_json(&dir.join("Contents.json"))?;
    if !crate::has_entries(&contents, "images", "filename") {
        return Ok(None);
    }
    let store = contents["images"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|e| e["idiom"] == "ios-marketing" && e["size"] == "1024x768" && e["scale"] == "1x" && e["filename"].is_string())
        .ok_or_else(|| format!("{}: a sticker icon set without its 1024x768 App Store image is not supported by this actool", dir.display()))?;
    let filename = store["filename"].as_str().expect("checked");
    let path = dir.join(filename);
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let (img, extended) = image::decode_png_extended(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    if extended.is_some() || (img.width, img.height) != (1024, 768) {
        return Err(format!("{}: a sticker icon with colours outside sRGB, or not 1024x768, is not supported by this actool", path.display()));
    }
    // No template rendering intent (flags 0), unlike an image set's.
    let image = SetImage { scale: 1, appearance: 0, device: (car::IDIOM_MARKETING, 0), direction: 0, identifier: id, flags: 0, filename: filename.to_string(), image: img, extended: None, slicing: None, whole: None, deployment: 0, attrs: None, unlinked: false };
    Ok(Some(Compiled {
        facets: vec![Facet { name: name.to_string(), attrs: vec![(car::ATTR_ELEMENT, car::ELEMENT_ICON), (car::ATTR_PART, car::PART_IMAGE), (car::ATTR_IDENTIFIER, id)] }],
        renditions: vec![standalone_rendition(&image).map_err(|e| format!("{}: {e}", path.display()))?],
        packable: Vec::new(),
        dropped_3x: false,
    }))
}

/// Added to the CSI flags of the images of a set for one language direction
/// alone.
const ONE_WAY: u32 = 64;

/// The direction an entry's `language-direction` names, 0 without one: None
/// for a value Xcode doesn't know, which it warns of and leaves out.
fn direction(entry: &serde_json::Value) -> Option<u16> {
    match entry.get("language-direction") {
        None => Some(0),
        Some(v) if v == "right-to-left" => Some(RIGHT_TO_LEFT),
        Some(v) if v == "left-to-right" => Some(LEFT_TO_RIGHT),
        Some(_) => None,
    }
}

const RIGHT_TO_LEFT: u16 = 4;
const LEFT_TO_RIGHT: u16 = 5;

/// Whether an entry counts for the directions of its set: one with a file or
/// without, whose device the platform's catalogs know, at a scale the device
/// has (1,249 probes).
fn counts(platform: &str, e: &serde_json::Value) -> bool {
    let (idiom, scale) = (e["idiom"].as_str().unwrap_or(""), e["scale"].as_str());
    let own = crate::colorset::own_idiom(platform).map(|o| o.0);
    let known = idiom == "universal"
        || match own {
            None => ["iphone", "ipad", "car", "mac", "watch"].contains(&idiom),
            Some(own) => idiom == own || ["iphone", "ipad", "mac"].contains(&idiom),
        };
    let has = match idiom {
        "ipad" | "mac" | "tv" => ["1x", "2x"].as_slice(),
        "car" => &["2x", "3x"],
        "watch" | "vision" => &["2x"],
        _ => &["1x", "2x", "3x"],
    };
    known
        && scale.is_none_or(|s| has.contains(&s))
        && !crate::colorset::own_leaves_out(platform, e)
        && !(idiom == "watch" && e.get("appearances").is_some())
        && !matches!(subtype(e, platform), Ok(ScreenWidth::Unknown))
}

/// The directions of a set's entries that count.
fn directions(platform: &str, listed: &[serde_json::Value]) -> Vec<u16> {
    listed.iter().filter(|e| counts(platform, e)).filter_map(direction).collect()
}

/// The slots the platform's own images take: each one's idiom, slot and
/// whether it names its scale.
type OwnSlots = Vec<(String, Slot, bool)>;

fn own_slots(dir: &std::path::Path, listed: &[serde_json::Value], platform: &str, left_out: &impl Fn(&serde_json::Value) -> bool) -> Result<OwnSlots, String> {
    let present = |e: &&serde_json::Value| e["filename"].as_str().is_some_and(|f| dir.join(f).is_file());
    listed
        .iter()
        .filter(present)
        .filter(|e| !left_out(e) && e.get("screen-width").is_none() && direction(e).is_some())
        .filter(|e| e["idiom"].as_str().is_some_and(|i| devices(platform).contains(&i)))
        .map(|e| Ok((e["idiom"].as_str().expect("checked").to_string(), slot(dir, e)?, e["scale"].is_string())))
        .collect()
}

/// The devices whose own images, together, take a universal one's place.
fn devices(platform: &str) -> &'static [&'static str] {
    match platform {
        "macosx" => &["mac"],
        "watch" => &["watch"],
        "atv" => &["tv"],
        "vision" => &["vision"],
        _ => &["iphone", "ipad", "car"],
    }
}

fn replaced(platform: &str, own: &OwnSlots, here: Slot) -> bool {
    devices(platform).iter().all(|d| own.iter().any(|o| o.0 == *d && o.1 == here))
}

/// Whether a set's images are keyed by their directions: when each has one.
fn directed(directions: &[u16]) -> bool {
    !directions.is_empty() && !directions.contains(&0)
}

/// Whether they are all for one direction.
fn one_way(directions: &[u16]) -> bool {
    directed(directions) && directions.iter().all(|d| *d == directions[0])
}

/// An image set of vector images (crate::vector): per appearance and idiom
/// (universal, or the Mac's on macOS, or iPhone's and iPad's on iOS for both
/// devices), one file without a scale, or one per scale. Xcode stores a
/// file (a Vector rendition) and draws bitmaps at each of the platform's
/// scales (1x to 3x on iOS, 1x and 2x on macOS and tvOS, 2x on watchOS and
/// visionOS), compiled and packed as a PNG's, flagged 4 (and 256 when the
/// set preserves its vector representation) beside the rendering intent's
/// flags (twenty-two probes, and eighteen of these rules):
/// - the file stored is the one at the highest of the platform's scales
///   (part 181, no scale); preserved, each file at its own scale (part 42),
///   one without a scale at 1x, and the 1x file even where the platform
///   draws no 1x (watchOS, visionOS);
/// - each scale is drawn from its own file, else from the 1x file, else
///   from the highest scale's; files at scales the platform doesn't use are
///   ignored;
/// - a file at scale `f` drawn at scale `t`: a PDF at its size over `f`
///   times `t`; an SVG at its size times `t` (Xcode doesn't divide), its
///   slice its size over `f` times `t`.
///
/// A PNG at 2x or 3x beside one universal 1x vector image takes its scale's
/// place, as a bitmap of its own (three probes, on iOS, macOS and tvOS), and
/// so on iOS and watchOS beside a PDF without a scale; beside an SVG without
/// one Xcode reports an error; other mixes are refused.
///
/// On watchOS a set with `auto-scaling` `auto` has a bitmap for each size of
/// watch too (`AUTO_SCALES`).
#[allow(clippy::too_many_arguments)]
fn vector_set(dir: &std::path::Path, listed: &[serde_json::Value], platform: &str, phone_and_pad: bool, relax: bool, flags: u32, preserves: bool, auto: bool, id: u16, out: &mut Compiled, images: &mut Vec<SetImage>) -> Result<(), String> {
    let scales: &[u32] = match platform {
        "ios" => &[1, 2, 3],
        "macosx" | "atv" => &[1, 2],
        "watch" | "vision" => &[2],
        _ => return Err(format!("{}: vector images for this platform are not supported by this actool", dir.display())),
    };
    // Per (appearance, idiom): its files, (scale or 0 without one, file).
    type Files = Vec<(u32, String)>;
    let mut bitmaps: Vec<(u32, car::Device, String)> = Vec::new();
    /// A file's kind, bytes and size in points.
    type Read = (crate::vector::Kind, Vec<u8>, (f64, f64));
    let mut groups: Vec<((u16, car::Device, u16), Files)> = Vec::new();
    // Whether an entry is of another platform, or at a scale or for an
    // appearance its device doesn't have.
    let own = crate::colorset::own_idiom(platform).map(|o| o.0);
    let left_out = |e: &serde_json::Value| {
        let (idiom, scale) = (e["idiom"].as_str().unwrap_or(""), e["scale"].as_str());
        match own {
            None => ["watch", "mac", "tv", "vision"].contains(&idiom) || (idiom == "ipad" && scale == Some("3x")) || (idiom == "car" && scale == Some("1x")),
            Some(own) => !["universal", own].contains(&idiom) || (["watch", "vision"].contains(&own) && idiom == own && scale == Some("1x")) || crate::colorset::own_leaves_out(platform, e) || (own == "watch" && e.get("appearances").is_some()),
        }
    };
    let known = ["universal", "iphone", "ipad", "car", "watch", "mac", "tv", "vision"];
    if let Some(e) = listed.iter().find(|e| e["filename"].as_str().is_some_and(|f| dir.join(f).is_file()) && !e["idiom"].as_str().is_some_and(|i| known.contains(&i))) {
        return Err(format!("{}: vector images for the idiom {} are not supported by this actool", dir.display(), e["idiom"]));
    }
    let directions = directions(platform, listed);
    let (directed, one_way) = (directed(&directions), one_way(&directions));
    let flags = if one_way { flags | ONE_WAY } else { flags };
    // One without a scale and one at 1x don't take each other's place here.
    let (named, unnamed): (OwnSlots, OwnSlots) = own_slots(dir, listed, platform, &left_out)?.into_iter().partition(|o| o.2);
    for entry in listed {
        let Some(filename) = entry["filename"].as_str() else { continue };
        if !dir.join(filename).is_file() {
            continue;
        }
        let Some(way) = direction(entry) else { continue };
        if left_out(entry) || (entry["idiom"] == "universal" && replaced(platform, if entry["scale"].is_string() { &named } else { &unnamed }, slot(dir, entry)?)) {
            continue;
        }
        // A PNG at a scale beside a 1x vector image takes that scale's place;
        // checked below, once the set's files are known.
        if crate::vector::Kind::of(filename).is_none() {
            let png = filename.to_ascii_lowercase().ends_with(".png");
            let scale = entry["scale"].as_str().and_then(|s| s.strip_suffix('x')).and_then(|n| n.parse::<u32>().ok());
            let plain = entry.as_object().unwrap().keys().all(|k| ["filename", "idiom", "scale", "screen-width"].contains(&k.as_str()));
            // A watch's, or one of a watch's sizes: an image of its own
            // beside the vector ones (five probes and two of the surveyed
            // apps' catalogs).
            let subtype = match subtype(entry, platform).map_err(|e| format!("{}: {e}", dir.display()))? {
                ScreenWidth::Unknown => continue,
                ScreenWidth::Subtype(v) => v,
            };
            let device = match entry["idiom"].as_str() {
                Some("universal") => (0, 0),
                Some("watch") if platform == "watch" => (car::IDIOM_WATCH, subtype),
                _ => (u16::MAX, 0),
            };
            if !png || scale.is_none_or(|s| !(2..=3).contains(&s)) || !plain || device.0 == u16::MAX || preserves {
                return Err(format!("{}: vector and bitmap images in one image set are not supported by this actool but for PNGs at 2x or 3x beside a universal 1x vector image", dir.display()));
            }
            bitmaps.push((scale.expect("checked"), device, filename.to_string()));
            continue;
        }
        for k in entry.as_object().unwrap().keys() {
            if !["filename", "idiom", "scale", "appearances", "screen-width", "language-direction"].contains(&k.as_str()) {
                return Err(format!("{}: the {k} key of a vector image is not supported by this actool", dir.display()));
            }
        }
        // Universal, or a device of the platform's.
        let idiom = match (entry["idiom"].as_str(), platform) {
            (Some("universal"), _) | (Some("mac"), "macosx") => 0,
            (Some("iphone"), "ios") if phone_and_pad => 1,
            (Some("ipad"), "ios") if phone_and_pad => 2,
            (Some("car"), "ios") if phone_and_pad => car::IDIOM_CAR,
            (Some("watch"), "watch") => car::IDIOM_WATCH,
            (Some("tv"), "atv") => car::IDIOM_TV,
            (Some("vision"), "vision") => car::IDIOM_VISION,
            _ => return Err(format!("{}: vector images for the idiom {} are not supported by this actool", dir.display(), entry["idiom"])),
        };
        let scale = match entry["scale"].as_str() {
            None => 0,
            Some(s) => s.strip_suffix('x').and_then(|n| n.parse::<u32>().ok()).filter(|n| (1..=3).contains(n)).ok_or_else(|| format!("{}: scale {s} is not supported by this actool", dir.display()))?,
        };
        let appearance = crate::colorset::appearance_for(entry, platform)
            .ok_or_else(|| format!("{}: the appearances {} are not supported by this actool", dir.display(), entry["appearances"]))?;
        let subtype = match subtype(entry, platform).map_err(|e| format!("{}: {e}", dir.display()))? {
            ScreenWidth::Unknown => continue,
            ScreenWidth::Subtype(v) => v,
        };
        let key = (appearance, (idiom, subtype), if directed { way } else { 0 });
        let at = match groups.iter().position(|g| g.0 == key) {
            Some(at) => at,
            None => {
                groups.push((key, Vec::new()));
                groups.len() - 1
            }
        };
        let files = &mut groups[at].1;
        if files.iter().any(|f| f.0 == scale || (f.0 == 0) != (scale == 0)) {
            return Err(format!("{}: two vector images for one scale, or one without a scale beside others, for one appearance and idiom are not supported by this actool", dir.display()));
        }
        files.push((scale, filename.to_string()));
    }
    if let Some(b) = bitmaps.iter().find(|b| b.1.1 != 0 && groups.iter().any(|g| g.0.1 == b.1)) {
        return Err(format!("{}: {} beside a vector image for the same watches is not supported by this actool", dir.display(), b.2));
    }
    // A watch's PNG takes its scale from a universal one beside it, as in a
    // set of PNGs (six probes).
    let watch: Vec<u32> = bitmaps.iter().filter(|b| b.1 == (car::IDIOM_WATCH, 0)).map(|b| b.0).collect();
    bitmaps.retain(|b| b.1 != (0, 0) || !watch.contains(&b.0));
    // The sizes of watch with images of their own.
    let sized: Vec<u16> = groups.iter().map(|g| g.0.1.1).chain(bitmaps.iter().map(|b| b.1.1)).filter(|&s| s != 0).collect();
    // Beside one for any watch, Xcode draws the other sizes from it in some
    // runs and from a watch size's in others (24 catalogs, compiled three
    // times and more); here always from it.
    if auto && groups.iter().any(|g| g.0.1.1 != 0) && groups.iter().any(|g| g.0.1 == (car::IDIOM_WATCH, 0)) {
        crate::in_doubt(&format!("{}: the images of watch sizes without their own may differ from Xcode's, which draws them from a watch size's image in some runs", dir.display()))?;
    }
    // A watch's image beside another at a different scale or direction, for one
    // appearance: Xcode draws the sizes of watch from both in some runs and
    // from one in others, or from either of two watch ones by direction (27
    // sets, compiled eight and ten times each: these 14 varied and the other
    // 13 never); here from both, or from the left-to-right one.
    let used = |g: &&((u16, car::Device, u16), Files)| g.0.1.1 == 0 && g.1.iter().any(|f| f.0 <= 1 || scales.contains(&f.0));
    if auto && groups.iter().filter(used).any(|g| g.0.1.0 == car::IDIOM_WATCH && groups.iter().filter(used).any(|o| o.0 != g.0 && o.0.0 == g.0.0)) {
        crate::in_doubt(&format!("{}: the images of the sizes of watch may differ from Xcode's, which draws them from another of its images in some runs", dir.display()))?;
    }
    // Which of them the other sizes are drawn from varies (nine probes).
    if auto && groups.iter().any(|g| g.0.1.1 != 0) && !groups.iter().any(|g| g.0.1 == (car::IDIOM_WATCH, 0)) {
        return Err(format!("{}: auto-scaled vector images for watch sizes without one for any watch are not supported by this actool", dir.display()));
    }
    if !bitmaps.is_empty() {
        let any = |kind| groups.iter().flat_map(|g| &g.1).any(|f| f.0 == 0 && crate::vector::Kind::of(&f.1) == Some(kind));
        // Beside an SVG without a scale, Xcode reports the error it reports
        // for a bitmap without one (nine probes), which fails rules_apple's
        // build; beside a PDF without one a PNG takes its scale's place (on
        // iOS and watchOS, five probes and three of the surveyed apps' sets).
        if any(crate::vector::Kind::Svg) {
            return Err(format!("{}: error: Image set has a child with bitmap content and the \"Any\" scale. The image set also has children with specific scales and content. Please remove the content with specific scales or change the content of the \"Any\" scale to vector content.", dir.display()));
        }
        let beside_any = ["ios", "watch"].contains(&platform) && any(crate::vector::Kind::Pdf);
        let universal = groups.iter().all(|g| g.0 == (0, (0, 0), 0)) || (platform == "watch" && groups.iter().all(|g| g.0.0 == 0));
        if !universal || groups.iter().any(|g| g.1.iter().any(|f| f.0 != if beside_any { 0 } else { 1 })) || (!beside_any && bitmaps.iter().any(|b| b.1 != (0, 0))) {
            return Err(format!("{}: PNGs beside vector images other than universal 1x ones, or PDFs without a scale for iOS and watchOS, are not supported by this actool", dir.display()));
        }
    }
    for (scale, device, name) in &bitmaps {
        if !scales.contains(scale) {
            continue;
        }
        let path = dir.join(name);
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let (image, extended) = image::decode_set_png(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        if extended.is_some() {
            return Err(format!("{}: a PNG with colours outside sRGB beside vector images is not supported by this actool", path.display()));
        }
        images.push(SetImage { scale: *scale, appearance: 0, device: *device, direction: 0, identifier: id, flags, filename: name.clone(), image, extended: None, slicing: None, whole: None, deployment: 0, attrs: None, unlinked: false });
    }
    let left_to_right: Vec<(u16, car::Device)> = groups.iter().filter(|g| g.0.2 == LEFT_TO_RIGHT).map(|g| (g.0.0, g.0.1)).collect();
    for ((appearance, device, direction), files) in groups {
        // The platform's: a file without a scale is its 1x.
        let files: Vec<(u32, String)> = files.into_iter().map(|(s, f)| (s.max(1), f)).filter(|(s, _)| scales.contains(s) || *s == 1).collect();
        let used: Vec<&(u32, String)> = files.iter().filter(|(s, _)| scales.contains(s)).collect();
        let Some(highest) = used.iter().max_by_key(|f| f.0).copied().or_else(|| files.iter().find(|f| f.0 == 1)) else {
            continue;
        };
        let read = |name: &str| -> Result<Read, String> {
            let path = dir.join(name);
            let kind = crate::vector::Kind::of(name).expect("a vector image");
            let data = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let points = crate::vector::size(kind, &data).map_err(|e| format!("{}: {e}", path.display()))?;
            Ok((kind, data, points))
        };
        let stored = |name: &str, kind, data: &[u8]| -> Result<Vec<u8>, String> {
            let (csi, error) = crate::vector::csi(name, kind, data, flags & ONE_WAY);
            match error {
                Some(e) if !relax => return Err(format!("{}: can't be stored as Xcode writes it again: {e}; --config=relax_actool_vector stores it as it is", dir.join(name).display())),
                Some(e) => crate::threads::say(format!("note: {name}: stored as it is, not as Xcode writes it again: {e}")),
                None => {}
            }
            Ok(csi)
        };
        let attrs_of = |part: u16, scale: Option<u16>| {
            let mut attrs = vec![(car::ATTR_IDENTIFIER, id), (car::ATTR_ELEMENT, car::ELEMENT_ICON), (car::ATTR_PART, part)];
            attrs.extend(scale.map(|s| (car::ATTR_SCALE, s)));
            if appearance != 0 {
                attrs.push((car::ATTR_APPEARANCE, appearance));
            }
            car::push_device(&mut attrs, device);
            if direction != 0 {
                attrs.push((car::ATTR_DIRECTION, direction));
            }
            attrs
        };
        if preserves {
            for (scale, name) in &files {
                let (kind, data, _) = read(name)?;
                out.renditions.push(Rendition { attrs: attrs_of(car::PART_VECTOR_IMAGE, Some(*scale as u16)), csi: stored(name, kind, &data)? });
            }
        } else {
            let (kind, data, _) = read(&highest.1)?;
            out.renditions.push(Rendition { attrs: attrs_of(car::PART_IMAGE, None), csi: stored(&highest.1, kind, &data)? });
        }
        let one = files.iter().find(|f| f.0 == 1);
        // The files warned of, once each.
        let mut doubtful: Vec<&String> = Vec::new();
        // Auto-scaled, a bitmap for each size of watch too, but those with an
        // image of their own.
        // A PNG in the place of its bitmap for any size leaves none to scale.
        let other_way = device.0 == car::IDIOM_WATCH && direction == RIGHT_TO_LEFT && left_to_right.contains(&(appearance, device));
        let sizes: Vec<(u16, f64)> = match device {
            (_, 0) if auto && !other_way && !bitmaps.iter().any(|b| b.1 == device) => AUTO_SCALES.iter().filter(|a| !sized.contains(&a.0)).copied().collect(),
            (_, subtype) => vec![(subtype, 1.0)],
        };
        for (&scale, &(subtype, factor)) in scales.iter().flat_map(|s| sizes.iter().map(move |z| (s, z))) {
            let device = (device.0, subtype);
            if bitmaps.iter().any(|b| (b.0, b.1) == (scale, device)) {
                continue;
            }
            let (from_scale, name) = match used.iter().find(|f| f.0 == scale) {
                Some(f) => (f.0, &f.1),
                None => one.or(Some(highest)).map(|f| (f.0, &f.1)).expect("a file"),
            };
            let (kind, data, points) = read(name)?;
            let path = dir.join(name);
            let size = (points.0 / from_scale as f64, points.1 / from_scale as f64);
            // An SVG is drawn at its own size times the scale.
            let drawn = match kind {
                crate::vector::Kind::Pdf => size,
                crate::vector::Kind::Svg => points,
            };
            let by = scale as f64 * factor;
            let pixels = (crate::vector::pixels(kind, drawn.0, by), crate::vector::pixels(kind, drawn.1, by));
            let (image, exact) = crate::vector::render(kind, &data, points, by * drawn.0 / points.0, pixels).map_err(|e| format!("{}: {e}", path.display()))?;
            if !exact && !relax {
                return Err(format!("{}: this vector image holds more than this actool is known to draw as Xcode does (fills, plain strokes and most gradients, in PDFs each through one clip at most); --config=relax_actool_vector accepts its own drawing", path.display()));
            }
            // Accepted without being sure of it.
            if !relax && !doubtful.contains(&name) {
                let at = by * drawn.0 / points.0;
                let doubt = if crate::vector::uneven_at_foot(kind, &data, points, at) {
                    Some("in pixels of a rectangle on its lower edge, which its path also goes below or meets at uneven heights")
                } else if crate::vector::twins_in_doubt(kind, &data, points, at, pixels) {
                    Some("by a level in a pixel where a path's outline runs along itself")
                } else if crate::vector::cuts_in_doubt(kind, &data, points, at, pixels) {
                    Some("by a level in a pixel where outlines cross or touch at one place")
                } else if crate::vector::level_edges_in_doubt(kind, &data, points, at, pixels) {
                    Some("by a level or two in a pixel beside an edge that is almost level")
                } else if crate::vector::thin_curves_in_doubt(kind, &data, points, at, pixels) {
                    Some("by a level in a pixel of a curve stroked at most a pixel wide")
                } else {
                    None
                };
                if let Some(doubt) = doubt {
                    crate::in_doubt(&format!("{}: the image may differ from Xcode's {doubt}", path.display()))?;
                    doubtful.push(name);
                }
            }
            // The slice, where it is short of the bitmap: from its top-left
            // corner (y counting from the bottom).
            // An auto-scaled one's is the size it isn't scaled to, whatever
            // the bitmap's (twenty images' at each size of watch).
            let slice = (crate::vector::slice_pixels(size.0, scale as f64), crate::vector::slice_pixels(size.1, scale as f64));
            let slicing = (slice != pixels).then(|| car::Slicing { layout: car::LAYOUT_ICON_IMAGE, slices: vec![[0, pixels.1.saturating_sub(slice.1), slice.0, slice.1]] });
            images.push(SetImage { scale, appearance, device, direction, identifier: id, flags: flags | 4 | if preserves { 256 } else { 0 }, filename: name.to_string(), image, extended: None, slicing, whole: None, deployment: 0, attrs: None, unlinked: false });
        }
    }
    Ok(())
}

/// Each size of watch's subtype and what an auto-scaled vector image's size
/// is multiplied by for it (twenty images' sizes, and four of the surveyed
/// apps'), the one for any watch first.
const AUTO_SCALES: [(u16, f64); 8] = [(0, 1.0), (320, 0.91), (340, 1.0), (384, 1.0), (390, 1.1), (430, 1.06), (484, 1.19), (502, 1.19)];

/// The devices an image's `screen-width` names.
enum ScreenWidth {
    /// CoreUI's subtype: a watch's, or 0 for any device.
    Subtype(u16),
    /// A value Xcode doesn't know: it warns and leaves the image out.
    Unknown,
}

/// The watch sizes Xcode knows by `screen-width`, and their subtypes: any
/// other value is unknown to it (28 probes, one of each value; `>176`,
/// `>198` and `>205` too).
const SCREEN_WIDTHS: [(&str, u16); 4] = [("<=145", 320), (">145", 384), (">161", 340), (">183", 390)];

/// An entry's `screen-width`, for watchOS and its own images; elsewhere, and
/// on a universal image, it isn't established.
fn subtype(entry: &serde_json::Value, platform: &str) -> Result<ScreenWidth, String> {
    let Some(width) = entry.get("screen-width") else { return Ok(ScreenWidth::Subtype(0)) };
    if platform != "watch" || entry["idiom"] != "watch" {
        return Err("the screen-width key of an image other than a watch's, for watchOS, is not supported by this actool".into());
    }
    Ok(SCREEN_WIDTHS.iter().find(|w| width == w.0).map_or(ScreenWidth::Unknown, |w| ScreenWidth::Subtype(w.1)))
}

/// Image sets' images, read for packing (`images`), and what they store
/// otherwise: their facets, JPEGs and vector images' renditions (`out`).
fn read_sets(sets: &[(String, std::path::PathBuf)], phone_and_pad: bool, platform: &str, relax_vector: bool, identifier: &impl Fn(&str) -> u16, out: &mut Compiled, images: &mut Vec<SetImage>) -> Result<(), String> {
    let named: Vec<(&String, &std::path::PathBuf, u16)> = sets.iter().map(|(name, dir)| (name, dir, identifier(name))).collect();
    let read = |(name, dir, id): &(&String, &std::path::PathBuf, u16)| {
        let (mut out, mut images) = (Compiled::default(), Vec::new());
        read_set(name, dir, *id, phone_and_pad, platform, relax_vector, &mut out, &mut images)?;
        Ok((out, images))
    };
    for (one, more) in crate::threads::map(&named, read)? {
        out.facets.extend(one.facets);
        out.renditions.extend(one.renditions);
        out.packable.extend(one.packable);
        out.dropped_3x |= one.dropped_3x;
        images.extend(more);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn read_set(name: &str, dir: &std::path::Path, id: u16, phone_and_pad: bool, platform: &str, relax_vector: bool, out: &mut Compiled, images: &mut Vec<SetImage>) -> Result<(), String> {
    let own = crate::colorset::own_idiom(platform);
    let contents = read_json(&dir.join("Contents.json"))?;
    for key in contents.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()).unwrap_or_default() {
        if !["images", "info", "properties"].contains(&key.as_str()) {
            return Err(format!("{}: the {key} key of an image set is not supported by this actool", dir.display()));
        }
    }
    // CSI flags: the rendering intent, automatic by default; Xcode also
    // reads it from `info` (WebRTC's web_view shell icons).
    let mut flags = match contents["info"]["template-rendering-intent"].as_str() {
        None => 16,
        Some("template") => 8,
        Some("original") => 0,
        Some(v) => return Err(format!("{}: the image set info template-rendering-intent = {v} is not supported by this actool", dir.display())),
    };
    let (mut preserves, mut auto) = (false, false);
    if let Some(props) = contents["properties"].as_object() {
        for (k, v) in props {
            match (k.as_str(), v.as_str()) {
                ("template-rendering-intent", Some("template")) => flags = 8,
                ("template-rendering-intent", Some("original")) => flags = 0,
                ("preserves-vector-representation", None) if v.is_boolean() => preserves = v.as_bool() == Some(true),
                // For watchOS (vector_set); nothing for iOS (two probes).
                ("auto-scaling", Some("auto")) if ["ios", "watch"].contains(&platform) => auto = platform == "watch",
                ("auto-scaling", Some("none")) if platform == "watch" => {}
                _ => return Err(format!("{}: the image set property {k} = {v} is not supported by this actool", dir.display())),
            }
        }
    }
    let mut scales = Vec::new();
    let listed = contents["images"].as_array().map(Vec::as_slice).unwrap_or_default();
    let vector = |e: &serde_json::Value| e["filename"].as_str().is_some_and(|f| crate::vector::Kind::of(f).is_some() && dir.join(f).is_file());
    if listed.iter().any(vector) {
        let before = (out.renditions.len(), images.len());
        vector_set(dir, listed, platform, phone_and_pad, relax_vector, flags, preserves, auto, id, out, images)?;
        // A set of other platforms' images has no facet, as one of PNGs.
        if (out.renditions.len(), images.len()) == before {
            // A universal one alone counts (a probe of every idiom and scale).
            out.dropped_3x |= own.is_some() && listed.iter().any(|e| vector(e) && e["scale"] == "3x" && e["idiom"] == "universal");
            return Ok(());
        }
        out.facets.push(Facet { name: name.to_string(), attrs: vec![(car::ATTR_ELEMENT, car::ELEMENT_ICON), (car::ATTR_PART, car::PART_IMAGE), (car::ATTR_IDENTIFIER, id)] });
        return Ok(());
    }
    if preserves {
        flags |= 256;
    }
    let present = |e: &&serde_json::Value| e["filename"].as_str().is_some_and(|f| dir.join(f).is_file());
    // Xcode gives every image of a set the layout of one of them, and cuts
    // only those of its kind (294 probes of two images each). Which one, and
    // the slices of the others, aren't established.
    let mut cuts: Vec<(&serde_json::Value, &serde_json::Value)> = listed.iter().filter(present).map(|e| (&e["resizing"]["mode"], &e["resizing"]["center"]["mode"])).collect();
    cuts.dedup();
    if cuts.len() > 1 && !crate::dmp2::storage_relaxed() {
        return Err(format!("{}: an image set whose images aren't all resizable in one way (their modes, and those of their centers) is not supported by this actool", dir.display()));
    }
    // Images without a scale (Any) beside images with one: Xcode reports
    // an error, which fails rules_apple's build. It reports it whatever
    // the images' idioms and appearances for iOS, macOS and tvOS (369 of
    // 369 sets of the holdouts); for watchOS and visionOS only for some,
    // not established: refused for every platform. For iOS and tvOS an
    // iPad or TV image at 3x and a vision one at 1x don't count (80
    // random sets on each, with and without appearances, where they
    // decided it; other idioms' other scales count, as before).
    let bitmaps: Vec<&serde_json::Value> = listed.iter().filter(present).collect();
    let ios_or_tv = own.is_none() || platform == "atv";
    let counts = |e: &&serde_json::Value| {
        let exempt = (e["scale"] == "3x" && (e["idiom"] == "ipad" || e["idiom"] == "tv")) || (e["scale"] == "1x" && e["idiom"] == "vision");
        e["scale"].is_string() && !(ios_or_tv && exempt)
    };
    if bitmaps.iter().any(|e| !e["scale"].is_string()) && bitmaps.iter().any(counts) {
        return Err(format!("{}: error: Image set has a child with bitmap content and the \"Any\" scale. The image set also has children with specific scales and content. Please remove the content with specific scales or change the content of the \"Any\" scale to vector content.", dir.display()));
    }
    // Left out: images at 3x but for iOS (any idiom; five probes), what
    // crate::colorset::own_leaves_out leaves out, and watchOS's and
    // visionOS's own images at 1x (one without a scale is kept; eight).
    // For iOS, iPad images at 3x and CarPlay ones at 1x, scales those
    // devices don't have (a probe of every idiom and scale against the
    // set without it, and eleven random sets).
    let left_out = |e: &serde_json::Value| {
        (own.is_some() && e["scale"] == "3x")
            || (own.is_none() && ((e["idiom"] == "ipad" && e["scale"] == "3x") || (e["idiom"] == "car" && e["scale"] == "1x")))
            || crate::colorset::own_leaves_out(platform, e)
            || (own.is_some_and(|(name, _)| ["watch", "vision"].contains(&name) && e["idiom"] == name) && e["scale"] == "1x")
    };
    let own_slots = own_slots(dir, listed, platform, &left_out)?;
    // The images kept: the entry, its file, idiom, subtype and direction.
    let mut chosen: Vec<(&serde_json::Value, &str, u16, u16, u16)> = Vec::new();
    // No images list is as an empty one (two probes).
    for entry in listed {
        let Some(filename) = entry["filename"].as_str() else { continue };
        // An image whose file is missing is left out, without a word
        // (one probe: rules_apple's imageset_missing_child).
        if !dir.join(filename).is_file() {
            continue;
        }
        for k in entry.as_object().unwrap().keys() {
            if !["filename", "idiom", "scale", "appearances", "resizing", "screen-width", "language-direction"].contains(&k.as_str()) {
                return Err(format!("{}: the {k} key of an image is not supported by this actool", dir.display()));
            }
        }
        let subtype = match subtype(entry, platform).map_err(|e| format!("{}: {e}", dir.display()))? {
            ScreenWidth::Unknown => continue,
            ScreenWidth::Subtype(v) => v,
        };
        let Some(direction) = direction(entry) else { continue };
        if left_out(entry) {
            out.dropped_3x |= own.is_some() && entry["scale"] == "3x";
            continue;
        }
        let here = slot(dir, entry)?;
        let idiom = match (entry["idiom"].as_str(), own) {
            (Some(n), Some((name, value))) if n == name => value,
            (Some("universal"), None) if replaced(platform, &own_slots, here) => continue,
            (Some("universal"), Some((name, _))) if replaced(platform, &own_slots, here) => {
                // One of them with a scale and one without: Xcode takes
                // either, from run to run (one of the holdout's catalogs).
                if own_slots.iter().any(|(_, s, named)| *s == here && *named != entry["scale"].is_string()) {
                    return Err(format!("{}: a {name} and a universal image for one scale and appearance, one naming the scale and one not, is not supported by this actool (Xcode takes either at random)", dir.display()));
                }
                continue;
            }
            (Some("universal"), _) => 0,
            (_, Some(_)) => continue,
            (Some("iphone"), None) => 1,
            (Some("ipad"), None) => 2,
            (Some("car"), None) => 4,
            // Other platforms' images, visionOS's too (seven catalogs, the
            // same without them).
            (Some("watch" | "mac" | "tv" | "vision"), None) => continue,
            _ => return Err(format!("{}: images for the idiom {} are not supported by this actool", dir.display(), entry["idiom"])),
        };
        if idiom != 0 && own.is_none() && !phone_and_pad {
            return Err(format!("{}: images for a device idiom without both --target-device iphone and ipad are not supported by this actool", dir.display()));
        }
        chosen.push((entry, filename, idiom, subtype, direction));
    }
    let directions = directions(platform, listed);
    let (directed, one_way) = (directed(&directions), one_way(&directions));
    if one_way {
        flags |= ONE_WAY;
    }
    for (entry, filename, idiom, subtype, direction) in chosen {
        let direction = if directed { direction } else { 0 };
        let lower = filename.to_ascii_lowercase();
        let jpeg = lower.ends_with(".jpg") || lower.ends_with(".jpeg");
        if !lower.ends_with(".png") && !jpeg {
            return Err(format!("{}/{filename}: image sets of images other than PNG and JPEG are not supported by this actool", dir.display()));
        }
        let scale = match entry["scale"].as_str() {
            None => 1,
            Some(s) => s.strip_suffix('x').and_then(|n| n.parse::<u32>().ok()).filter(|n| (1..=3).contains(n)).ok_or_else(|| format!("{}: scale {s} is not supported by this actool", dir.display()))?,
        };
        let appearance = crate::colorset::appearance_for(entry, platform)
            .ok_or_else(|| format!("{}: the appearances {} are not supported by this actool", dir.display(), entry["appearances"]))?;
        if platform == "watch" && appearance != 0 {
            continue;
        }
        if scales.contains(&(scale, appearance, idiom, subtype, direction)) {
            return Err(format!("{}: two images at scale {scale}x for one appearance and idiom", dir.display()));
        }
        scales.push((scale, appearance, idiom, subtype, direction));
        let path = dir.join(filename);
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        // A JPEG is stored on its own, as it is but for its comments.
        if jpeg {
            if entry.get("resizing").is_some() {
                return Err(format!("{}: a resizable JPEG is not supported by this actool", dir.display()));
            }
            let (stored, width, height, orientation) = stored_jpeg(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
            let mut attrs = vec![(car::ATTR_SCALE, scale as u16), (car::ATTR_IDENTIFIER, id), (car::ATTR_ELEMENT, car::ELEMENT_ICON), (car::ATTR_PART, car::PART_IMAGE)];
            if appearance != 0 {
                attrs.push((car::ATTR_APPEARANCE, appearance));
            }
            car::push_device(&mut attrs, (idiom, subtype));
            if direction != 0 {
                attrs.push((car::ATTR_DIRECTION, direction));
            }
            out.renditions.push(Rendition { attrs, csi: car::jpeg_csi(filename, width, height, scale, flags, orientation, &stored) });
            continue;
        }
        let (img, extended) = image::decode_set_png(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        if extended.is_some() && img.is_gray() {
            return Err(format!("{}: a grey image with colours outside sRGB is not supported by this actool", path.display()));
        }
        let whole = entry.get("resizing").map(|_| (all_opaque(&img), img.is_gray()));
        let (img, slicing) = match entry.get("resizing") {
            None => (img, None),
            Some(_) if extended.is_some() => return Err(format!("{}: a resizable image with colours outside sRGB is not supported by this actool", path.display())),
            Some(r) => {
                let (img, slicing) = resizing(r, &img).map_err(|e| format!("{}: {e}", path.display()))?;
                (img, Some(slicing))
            }
        };
        images.push(SetImage { scale, appearance, device: (idiom, subtype), direction, identifier: id, flags, filename: filename.to_string(), image: img, extended, slicing, whole, deployment: 0, attrs: None, unlinked: false });
    }
    if !scales.is_empty() {
        out.facets.push(Facet { name: name.to_string(), attrs: vec![(car::ATTR_ELEMENT, car::ELEMENT_ICON), (car::ATTR_PART, car::PART_IMAGE), (car::ATTR_IDENTIFIER, id)] });
    }
    Ok(())
}

fn image_attrs(i: &SetImage) -> Vec<(u16, u16)> {
    if let Some(attrs) = &i.attrs {
        return attrs.clone();
    }
    let mut attrs = vec![(car::ATTR_SCALE, i.scale as u16), (car::ATTR_IDENTIFIER, i.identifier), (car::ATTR_ELEMENT, car::ELEMENT_ICON), (car::ATTR_PART, car::PART_IMAGE)];
    if i.appearance != 0 {
        attrs.push((car::ATTR_APPEARANCE, i.appearance));
    }
    car::push_device(&mut attrs, i.device);
    if i.direction != 0 {
        attrs.push((car::ATTR_DIRECTION, i.direction));
    }
    attrs
}

/// The attributes of an image's 16-bit rendition: gamut 1.
fn image_attrs16(i: &SetImage) -> Vec<(u16, u16)> {
    let mut attrs = image_attrs(i);
    attrs.push((car::ATTR_GAMUT, 1));
    attrs
}

/// An image's 16-bit rendition on its own.
fn standalone16(i: &SetImage) -> Result<Rendition, String> {
    let (w, h) = (i.image.width, i.image.height);
    let halves = i.extended.as_ref().expect("a 16-bit rendition");
    let alpha: Vec<u8> = i.image.data.chunks_exact(4).map(|p| p[3]).collect();
    let opaque = is_opaque(i);
    let data = dmp2::encode16(w, h, halves, &alpha, opaque).map_err(|e| format!("{}: {e}", i.filename))?;
    Ok(Rendition { attrs: image_attrs16(i), csi: car::dmp2_pixels_csi(&i.filename, w as u32, h as u32, i.scale, i.flags, car::Pixels::Half, opaque, &data, None) })
}

fn is_gray(i: &SetImage) -> bool {
    i.whole.map_or_else(|| i.image.is_gray(), |w| w.1)
}

fn standalone_rendition(i: &SetImage) -> Result<Rendition, String> {
    let (w, h) = (i.image.width, i.image.height);
    // A symbol's only bitmap (watchOS's, of a catalog of one): layout 0, as
    // its links' own (two probes), and grey whatever it is.
    let symbol = (i.deployment != 0).then(|| car::Slicing { layout: 0, slices: vec![[0, 0, w as u32, h as u32]] });
    if is_gray(i) {
        let bgra = i.image.premultiplied_bgra();
        let ga: Vec<u8> = bgra.chunks_exact(4).flat_map(|p| [p[0], p[3]]).collect();
        let opaque = is_opaque(i);
        let data = dmp2::encode_gray(w, h, &ga, opaque).map_err(|e| format!("{}: {e}", i.filename))?;
        return Ok(Rendition { attrs: image_attrs(i), csi: car::dmp2_pixels_csi(&i.filename, w as u32, h as u32, i.scale, i.flags, car::Pixels::Gray, opaque, &data, symbol.as_ref().or(i.slicing.as_ref())) });
    }
    let data = dmp2::encode(w, h, &i.image.premultiplied_bgra(), is_opaque(i)).map_err(|e| format!("{}: {e}", i.filename))?;
    Ok(Rendition { attrs: image_attrs(i), csi: car::dmp2_pixels_csi(&i.filename, w as u32, h as u32, i.scale, i.flags, car::Pixels::Bgra, true, &data, i.slicing.as_ref()) })
}

/// Whether the image is a bitmap drawn from a vector image (vector_set).
/// The images a next-fit atlas takes: those whose cumulative area stays
/// below `cap`, and one more.
fn next_fit_take(blocks: &[(u32, u32)], cap: usize) -> usize {
    let mut area = 0;
    let mut k = 0;
    while k < blocks.len() && area + (blocks[k].0 as usize) * (blocks[k].1 as usize) < cap {
        area += (blocks[k].0 as usize) * (blocks[k].1 as usize);
        k += 1;
    }
    (k + 1).min(blocks.len())
}

/// The images Xcode's atlas takes (traced from CoreThemeDefinition's packer):
/// the k whose cumulative area stays below the cap are packed; with E the
/// packer's count of empty nodes, if more than E images remain beyond them,
/// k + E are packed too, and if that leaves the enclosing size unchanged the
/// atlas takes k + E + 1; otherwise, as when at most E remain, it takes
/// k + 1. 162 equal-image and 70 random mixed-size probe catalogs exact.
fn xcode_atlas_take(blocks: &[(u32, u32)], cap: usize) -> usize {
    let mut area = 0;
    let mut k = 0;
    while k < blocks.len() && area + (blocks[k].0 as usize) * (blocks[k].1 as usize) < cap {
        area += (blocks[k].0 as usize) * (blocks[k].1 as usize);
        k += 1;
    }
    if k >= blocks.len() {
        return blocks.len();
    }
    let (size, empty) = crate::iconset::pack::probe(&blocks[..k]);
    let take = if blocks.len() - k > empty && crate::iconset::pack::probe(&blocks[..k + empty]).0 == size { k + empty + 1 } else { k + 1 };
    take.min(blocks.len())
}

fn drawn(i: &SetImage) -> bool {
    i.flags & 4 != 0
}

/// One atlas of a scale's packable images, as `dmp2`, and a link to it per
/// image.
fn all_opaque(image: &image::Rgba) -> bool {
    image.data.chunks_exact(4).all(|p| p[3] == 255)
}

fn is_opaque(i: &SetImage) -> bool {
    i.whole.map_or_else(|| all_opaque(&i.image), |w| w.0)
}

#[allow(clippy::too_many_arguments)]
fn pack(scale: u32, (appearance, device, deployment): (u16, car::Device, u16), opaque: bool, gray: bool, index: u16, images: &[&SetImage], renditions: &mut Vec<Rendition>) -> Result<(), String> {
    let blocks: Vec<(u32, u32)> = images.iter().map(|i| (i.image.width as u32, i.image.height as u32)).collect();
    let (positions, (rw, rh)) = crate::iconset::pack::pack(&blocks);
    let (aw, ah) = ((rw + 1).div_ceil(2) * 2, (rh + 1).div_ceil(2) * 2);
    let stride = aw as usize * 4;
    let mut pixels = vec![0u8; stride * ah as usize];
    let mut key = vec![(car::ATTR_ELEMENT, car::ELEMENT_PACKED), (car::ATTR_PART, car::PART_PACKED), (car::ATTR_SCALE, scale as u16)];
    if index > 0 {
        key.push((car::ATTR_DIMENSION1, index));
    }
    if appearance != 0 {
        key.push((car::ATTR_APPEARANCE, appearance));
    }
    car::push_device(&mut key, device);
    // Symbols' atlases: keyed by their deployment attribute too (probes).
    if deployment != 0 {
        key.push((car::ATTR_DEPLOYMENT, deployment));
    }
    for (i, (x, y)) in images.iter().zip(&positions) {
        let (w, h) = (i.image.width as u32, i.image.height as u32);
        crate::iconset::place(&mut pixels, stride, ah, &i.image.premultiplied_bgra(), *x, *y, w, h);
        let pixels = if gray { car::Pixels::Gray } else { car::Pixels::Bgra };
        if i.unlinked {
            continue;
        }
        let own = if i.deployment != 0 { 0 } else { i.slicing.as_ref().map_or(car::LAYOUT_ICON_IMAGE, |s| s.layout) };
        renditions.push(Rendition { attrs: image_attrs(i), csi: car::link_csi_layout(&i.filename, (*x, *y, w, h), scale, i.flags, pixels, &key, i.slicing.as_ref(), own) });
    }
    let name = format!("ZZZZPackedAsset-{scale}.{}.{}-gamut0", opaque as u8, gray as u8);
    // An atlas of an icon set's icons alone is encoded as the icon set's
    // own atlases are (a probe; beside image sets' images, as theirs, two).
    if images.iter().all(|i| i.attrs.is_some() && i.deployment == 0) {
        if gray {
            let padded = (aw as usize * 2).div_ceil(32) * 32;
            let mut rows = vec![0u8; padded * ah as usize];
            for (row, src) in rows.chunks_exact_mut(padded).zip(pixels.chunks_exact(stride)) {
                for (to, p) in row.chunks_exact_mut(2).zip(src.chunks_exact(4)) {
                    to.copy_from_slice(&[p[0], if opaque { 255 } else { p[3] }]);
                }
            }
            renditions.push(Rendition { attrs: key, csi: car::packed_gray_csi(&name, aw, ah, scale, &rows, padded, car::MlecVersions::opacity(opaque)) });
            return Ok(());
        }
        let padded = car::stride(aw as usize);
        let mut rows = vec![0u8; padded * ah as usize];
        for (row, src) in rows.chunks_exact_mut(padded).zip(pixels.chunks_exact(stride)) {
            row[..stride].copy_from_slice(src);
        }
        renditions.push(Rendition { attrs: key, csi: car::packed_csi(&name, aw, ah, scale, &rows, car::MlecVersions::opacity(opaque)) });
        return Ok(());
    }
    // Opaque as its group is, its transparent padding notwithstanding.
    let data = if gray {
        // An opaque grey atlas is opaque throughout, its padding too.
        let ga: Vec<u8> = pixels.chunks_exact(4).flat_map(|p| [p[0], if opaque { 255 } else { p[3] }]).collect();
        dmp2::encode_gray(aw as usize, ah as usize, &ga, opaque)
    } else {
        dmp2::encode(aw as usize, ah as usize, &pixels, opaque)
    }
    .map_err(|e| format!("{name}: {e}"))?;
    let pixels = if gray { car::Pixels::Gray } else { car::Pixels::Bgra };
    renditions.push(Rendition { attrs: key, csi: car::packed_dmp2_csi(&name, aw, ah, scale, pixels, opaque, &data) });
    Ok(())
}

/// One atlas of a scale's packable 16-bit renditions (gamut 1), packed as
/// their 8-bit renditions are.
fn pack16(scale: u32, (appearance, device): (u16, car::Device), opaque: bool, index: u16, images: &[&SetImage], renditions: &mut Vec<Rendition>) -> Result<(), String> {
    let blocks: Vec<(u32, u32)> = images.iter().map(|i| (i.image.width as u32, i.image.height as u32)).collect();
    let (positions, (rw, rh)) = crate::iconset::pack::pack(&blocks);
    let (aw, ah) = ((rw + 1).div_ceil(2) * 2, (rh + 1).div_ceil(2) * 2);
    let mut halves = vec![0u16; 4 * (aw * ah) as usize];
    let mut alpha = vec![0u8; (aw * ah) as usize];
    let mut key = vec![(car::ATTR_ELEMENT, car::ELEMENT_PACKED), (car::ATTR_PART, car::PART_PACKED), (car::ATTR_SCALE, scale as u16), (car::ATTR_GAMUT, 1)];
    if index > 0 {
        key.push((car::ATTR_DIMENSION1, index));
    }
    if appearance != 0 {
        key.push((car::ATTR_APPEARANCE, appearance));
    }
    car::push_device(&mut key, device);
    for (i, (x, y)) in images.iter().zip(&positions) {
        let (w, h) = (i.image.width, i.image.height);
        let source = i.extended.as_ref().expect("a 16-bit rendition");
        let source_alpha: Vec<u8> = i.image.data.chunks_exact(4).map(|p| p[3]).collect();
        crate::iconset::place_n(&mut halves, aw as usize, 4, ah, source, *x, *y, w as u32, h as u32);
        crate::iconset::place_n(&mut alpha, aw as usize, 1, ah, &source_alpha, *x, *y, w as u32, h as u32);
        if i.unlinked {
            continue;
        }
        renditions.push(Rendition {
            attrs: image_attrs16(i),
            csi: car::link_csi_format(&i.filename, (*x, *y, w as u32, h as u32), scale, i.flags, car::Pixels::Half, &key, None),
        });
    }
    let name = format!("ZZZZPackedAsset-{scale}.{}.0-gamut1", opaque as u8);
    let data = dmp2::encode16(aw as usize, ah as usize, &halves, &alpha, opaque).map_err(|e| format!("{name}: {e}"))?;
    renditions.push(Rendition { attrs: key, csi: car::packed_dmp2_csi(&name, aw, ah, scale, car::Pixels::Half, opaque, &data) });
    Ok(())
}

/// A sprite atlas (`.spriteatlas`): its name (a namespacing folder's prefix
/// included), its directory and its image sets by name (the folder's prefix
/// too, not the atlas's).
pub struct Atlas {
    pub name: String,
    pub dir: std::path::PathBuf,
    pub members: Vec<(String, std::path::PathBuf)>,
}

/// Element and part of an atlas's list of its images (layout 1005).
const PART_ATLAS_CONTENTS: u16 = 127;

/// Sprite atlases, packed as Xcode packs them explicitly (probes, Xcode
/// 27.2; docs/clean-room/actool.md "Sprite atlases"): each image trimmed
/// to its pixels that aren't fully transparent; per scale, one atlas
/// (`ZZZZExplicitlyPackedAsset-<scale>.0.0-gamut0`, keyed by the sprite
/// atlas's identifier), ARGB whatever its images, with no cap on its size,
/// packed as image sets' atlases are; and, at 1x, the list of its image
/// sets' names. Images other than PNGs, for an appearance or an idiom,
/// resizable or beyond sRGB, aren't established and are refused.
pub fn compile_atlases(atlases: &[Atlas], phone_and_pad: bool, platform: &str, identifier: impl Fn(&str) -> u16) -> Result<Compiled, String> {
    let mut out = Compiled::default();
    for atlas in atlases {
        let contents = read_json(&atlas.dir.join("Contents.json"))?;
        for key in contents.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()).unwrap_or_default() {
            if key != "info" {
                return Err(format!("{}: the {key} key of a sprite atlas is not supported by this actool", atlas.dir.display()));
            }
        }
        let mut own = Compiled::default();
        let mut images: Vec<SetImage> = Vec::new();
        read_sets(&atlas.members, phone_and_pad, platform, false, &identifier, &mut own, &mut images)?;
        if !own.renditions.is_empty() {
            return Err(format!("{}: images other than PNGs in a sprite atlas are not supported by this actool", atlas.dir.display()));
        }
        if let Some(i) = images.iter().find(|i| i.appearance != 0 || i.device != (0, 0) || i.slicing.is_some() || i.extended.is_some()) {
            return Err(format!("{}: {}: an image for an appearance or an idiom, resizable or beyond sRGB, in a sprite atlas is not supported by this actool", atlas.dir.display(), i.filename));
        }
        if images.is_empty() {
            return Err(format!("{}: a sprite atlas without images is not supported by this actool", atlas.dir.display()));
        }
        let id = identifier(&atlas.name);
        // Its image sets' names, ignoring case as ASCII lower case does
        // (`_x` first, `a10`, `A2`, `a9`, `alpha`, `Beta`: a probe of 13
        // names); other names' order isn't established.
        let mut names: Vec<&str> = own.facets.iter().map(|f| f.name.as_str()).collect();
        for (name, dir) in &atlas.members {
            if !names.contains(&name.as_str()) && listed_without_images(platform, dir)? {
                names.push(name);
            }
        }
        if let Some(n) = names.iter().find(|n| !n.is_ascii()) {
            return Err(format!("{}: the name {n} (not ASCII) in a sprite atlas is not supported by this actool", atlas.dir.display()));
        }
        names.sort_by(|a, b| a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()).then(a.cmp(b)));
        out.renditions.push(Rendition {
            attrs: vec![(car::ATTR_ELEMENT, car::ELEMENT_PACKED), (car::ATTR_PART, PART_ATLAS_CONTENTS), (car::ATTR_SCALE, 1), (car::ATTR_IDENTIFIER, id)],
            csi: car::atlas_contents_csi(&names),
        });
        out.facets.extend(own.facets);
        out.facets.push(Facet { name: atlas.name.clone(), attrs: vec![(car::ATTR_ELEMENT, car::ELEMENT_PACKED), (car::ATTR_IDENTIFIER, id)] });
        let mut scales: Vec<u32> = images.iter().map(|i| i.scale).collect();
        scales.sort();
        scales.dedup();
        for scale in scales {
            let mut group: Vec<(&SetImage, Trim)> = images.iter().filter(|i| i.scale == scale).map(|i| (i, trim(&i.image))).collect();
            group.sort_by_key(|(i, t)| (std::cmp::Reverse(t.w * t.h), i.direction, i.identifier));
            explicit_packs(scale, id, &group, &mut out.renditions)?;
        }
    }
    Ok(out)
}

/// Whether a sprite atlas lists the name of an image set that gives it no
/// image: for watchOS, tvOS and visionOS, one with a universal image at 3x,
/// which is left out (160 probes of a set without images, for each reason);
/// for watchOS, only one without an appearance. Beside a 3x image of the
/// platform's own, which may take its place, it isn't established.
fn listed_without_images(platform: &str, dir: &std::path::Path) -> Result<bool, String> {
    let Some((own, _)) = crate::colorset::own_idiom(platform).filter(|_| platform != "macosx") else { return Ok(false) };
    let contents = read_json(&dir.join("Contents.json"))?;
    let at_3x = |idiom: &str| {
        let of = |e: &&serde_json::Value| e["idiom"] == idiom && e["scale"] == "3x" && direction(e).is_some() && e["filename"].as_str().is_some_and(|f| dir.join(f).is_file());
        contents["images"].as_array().into_iter().flatten().filter(of).any(|e| platform != "watch" || e.get("appearances").is_none())
    };
    if at_3x("universal") && at_3x(own) {
        return Err(format!("{}: a universal image and a {own} one at 3x, without others, in a sprite atlas are not supported by this actool", dir.display()));
    }
    Ok(at_3x("universal"))
}

/// An image trimmed to the rectangle of its pixels that aren't fully
/// transparent (x and y from the top left); a fully transparent one to its
/// top-left pixel (a probe each of every side and all four, and of a clear
/// image).
struct Trim {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
}

fn trim(img: &image::Rgba) -> Trim {
    let (w, h) = (img.width, img.height);
    let seen = |x: usize, y: usize| img.data[(y * w + x) * 4 + 3] != 0;
    let rows: Vec<usize> = (0..h).filter(|&y| (0..w).any(|x| seen(x, y))).collect();
    let cols: Vec<usize> = (0..w).filter(|&x| (0..h).any(|y| seen(x, y))).collect();
    match (rows.first(), rows.last(), cols.first(), cols.last()) {
        (Some(&t), Some(&b), Some(&l), Some(&r)) => Trim { x: l, y: t, w: r - l + 1, h: b - t + 1 },
        _ => Trim { x: 0, y: 0, w: 1, h: 1 },
    }
}

/// An explicit atlas's packing of `blocks` (in order): their positions
/// and its size, each side the root's plus one, rounded up to even.
fn explicit_layout(blocks: &[(u32, u32)]) -> (Vec<(u32, u32)>, (u32, u32)) {
    let (positions, (rw, rh)) = crate::iconset::pack::pack(blocks);
    (positions, ((rw + 1).div_ceil(2) * 2, (rh + 1).div_ceil(2) * 2))
}

/// The area of trimmed images an explicit atlas holds before it closes:
/// 0.85 of 2048 by 2048 (between 3,564,800 and 3,566,400 from probes of
/// 40 by 40 to 512 by 512 images, Xcode's grid tile set template, and 2x
/// images, whose cap is the same).
const EXPLICIT_AREA: usize = 3_565_159;

/// The runs of `blocks` (trimmed sizes, in order) each explicit atlas
/// holds: as Xcode's packer is asked, each atlas takes the images whose
/// cumulative area stays below `EXPLICIT_AREA` and then as many more as
/// the packer's empty nodes allow (`xcode_atlas_take`, the image-set
/// rule; probes of 12 catalogs of 20 to 3000 images, of one to three
/// atlases, equal, trimmed, mixed and random sizes, every packer call as
/// Xcode's). An atlas's size isn't capped: 17 images of 512 by 512 pack
/// to 2570 by 2056.
fn atlas_runs(blocks: &[(u32, u32)]) -> Vec<std::ops::Range<usize>> {
    let mut runs = Vec::new();
    let mut start = 0;
    while start < blocks.len() {
        let end = start + xcode_atlas_take(&blocks[start..], EXPLICIT_AREA);
        runs.push(start..end);
        start = end;
    }
    runs
}

/// One scale's images packed into its explicit atlases (dimension1 1, 2,
/// ... after the first) and their links.
fn explicit_packs(scale: u32, id: u16, group: &[(&SetImage, Trim)], renditions: &mut Vec<Rendition>) -> Result<(), String> {
    let blocks: Vec<(u32, u32)> = group.iter().map(|(_, t)| (t.w as u32, t.h as u32)).collect();
    for (index, run) in atlas_runs(&blocks).into_iter().enumerate() {
        let (positions, dims) = explicit_layout(&blocks[run.clone()]);
        explicit_pack(scale, id, index as u16, &group[run], &positions, dims, renditions)?;
    }
    Ok(())
}

/// One explicit atlas, `index` among its scale's, and its images' links.
#[allow(clippy::too_many_arguments)]
fn explicit_pack(scale: u32, id: u16, index: u16, group: &[(&SetImage, Trim)], positions: &[(u32, u32)], (aw, ah): (u32, u32), renditions: &mut Vec<Rendition>) -> Result<(), String> {
    let stride = aw as usize * 4;
    let mut pixels = vec![0u8; stride * ah as usize];
    let mut key = vec![(car::ATTR_ELEMENT, car::ELEMENT_PACKED), (car::ATTR_PART, car::PART_PACKED), (car::ATTR_SCALE, scale as u16), (car::ATTR_IDENTIFIER, id)];
    if index > 0 {
        key.push((car::ATTR_DIMENSION1, index));
    }
    for ((i, t), (x, y)) in group.iter().zip(positions) {
        let bgra = i.image.premultiplied_bgra();
        let iw = i.image.width;
        let cropped: Vec<u8> = (t.y..t.y + t.h).flat_map(|r| bgra[(r * iw + t.x) * 4..(r * iw + t.x + t.w) * 4].to_vec()).collect();
        crate::iconset::place(&mut pixels, stride, ah, &cropped, *x, *y, t.w as u32, t.h as u32);
        let trimmed = (t.w, t.h) != (iw, i.image.height);
        let format = if is_gray(i) { car::Pixels::Gray } else { car::Pixels::Bgra };
        renditions.push(Rendition {
            attrs: image_attrs(i),
            csi: car::explicit_link_csi(
                &i.filename,
                (*x, *y, t.w as u32, t.h as u32),
                (iw as u32, i.image.height as u32),
                trimmed.then_some((t.x as u32, t.y as u32)),
                scale,
                i.flags,
                format,
                &key,
            ),
        });
    }
    // Its images' keys, by direction and then identifier, whatever their
    // sizes (60 probes).
    let mut members: Vec<Vec<(u16, u16)>> = group.iter().map(|(i, _)| image_attrs(i)).collect();
    let value = |k: &[(u16, u16)], of: u16| k.iter().find(|a| a.0 == of).map_or(0, |a| a.1);
    members.sort_by_key(|k| (value(k, car::ATTR_DIRECTION), value(k, car::ATTR_IDENTIFIER)));
    let name = format!("ZZZZExplicitlyPackedAsset-{scale}.0.0-gamut0");
    let data = dmp2::encode(aw as usize, ah as usize, &pixels, false).map_err(|e| format!("{name}: {e}"))?;
    renditions.push(Rendition { attrs: key, csi: car::explicit_packed_csi(&name, aw, ah, scale, &members, &data) });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{atlas_runs, directed, directions, one_way};

    #[test]
    fn directions_are_used_when_every_entry_that_counts_has_one() {
        let set = |platform: &str, other: serde_json::Value| {
            let listed = [serde_json::json!({"idiom": "universal", "scale": "2x", "filename": "r.png", "language-direction": "right-to-left"}), other];
            let found = directions(platform, &listed);
            (directed(&found), one_way(&found))
        };
        // An entry without a direction, of devices and at scales that count
        // and that don't (1,249 probes).
        for (platform, idiom, scale, counts) in [
            ("ios", "universal", "3x", true),
            ("ios", "ipad", "2x", true),
            ("ios", "ipad", "3x", false),
            ("ios", "car", "1x", false),
            ("ios", "tv", "1x", false),
            ("ios", "watch", "2x", true),
            ("macosx", "watch", "2x", false),
            ("macosx", "iphone", "3x", true),
            ("atv", "tv", "1x", true),
            ("watch", "watch", "1x", false),
            ("vision", "vision", "2x", true),
        ] {
            assert_eq!(set(platform, serde_json::json!({"idiom": idiom, "scale": scale})), (!counts, !counts), "{platform} {idiom} {scale}");
        }
        // The other direction, without a file, and one Xcode doesn't know.
        assert_eq!(set("ios", serde_json::json!({"idiom": "universal", "language-direction": "left-to-right"})), (true, false));
        assert_eq!(set("ios", serde_json::json!({"idiom": "universal", "language-direction": "up"})), (true, true));
    }

    #[test]
    fn explicit_atlases_split_as_xcodes_do() {
        // Xcode's packer calls on sprite atlases of equal images (probes of
        // 2026-12-07): 80 of 256 by 256 pack 55 then 25; 150 of them 55,
        // 55, 40; 20 of 512 by 512 pack 17 then 3; 45 of them 17, 17, 11;
        // 60 of 300 by 300 40 then 20; 480 of 100 by 100 357 then 123;
        // 1150 of 64 by 64 871 then 279; 3000 of 40 by 40 2250 then 750;
        // 70 of 282 by 292 (trimmed) 47 then 23.
        for (w, h, n, want) in [(256, 256, 80, vec![0..55, 55..80]), (256, 256, 150, vec![0..55, 55..110, 110..150]), (512, 512, 20, vec![0..17, 17..20]), (512, 512, 45, vec![0..17, 17..34, 34..45]), (300, 300, 60, vec![0..40, 40..60]), (100, 100, 480, vec![0..357, 357..480]), (64, 64, 1150, vec![0..871, 871..1150]), (40, 40, 3000, vec![0..2250, 2250..3000]), (282, 292, 70, vec![0..47, 47..70])] {
            assert_eq!(atlas_runs(&vec![(w, h); n]), want, "{n} of {w}x{h}");
        }
        assert_eq!(atlas_runs(&[(10, 10); 3]), vec![0..3]);
    }

    #[test]
    fn atlases_take_what_xcodes_do() {
        // Equal images (w, h) at a scale, N of them: Xcode's first atlas (probes of 2026-12-07).
        for (w, h, scale, n, want) in [(20, 90, 1, 14, 14), (20, 90, 1, 13, 11), (20, 90, 1, 15, 14), (20, 90, 1, 11, 11), (10, 90, 1, 27, 27), (10, 90, 1, 26, 21), (54, 60, 3, 20, 20), (54, 60, 3, 19, 17), (45, 60, 3, 25, 25), (45, 60, 3, 24, 21), (60, 54, 3, 29, 17), (50, 30, 1, 25, 13), (30, 45, 1, 26, 14), (45, 45, 2, 30, 21), (10, 20, 1, 103, 91)] {
            let blocks = vec![(w, h); n];
            assert_eq!(super::xcode_atlas_take(&blocks, 18_050 * scale), want, "{w}x{h}@{scale} x{n}");
        }
        // The packer's empty-node count (padded blocks), from the direct probe.
        for (blocks, want) in [(vec![(20u32, 90u32); 1], 2usize), (vec![(20, 90); 2], 4), (vec![(20, 90); 3], 3), (vec![(20, 90); 10], 3), (vec![(20, 90); 14], 7), (vec![(20, 90); 19], 3)] {
            assert_eq!(crate::iconset::pack::probe(&blocks).1, want, "{blocks:?}");
        }
        let mixed: Vec<(u32, u32)> = (0..16).map(|i| if i % 2 == 0 { (60, 54) } else { (20, 90) }).collect();
        assert_eq!(crate::iconset::pack::probe(&mixed[..9]).1, 3);
        assert_eq!(crate::iconset::pack::probe(&mixed[..10]).1, 3);
        assert_eq!(crate::iconset::pack::probe(&mixed[..11]).1, 4);
        assert_eq!(crate::iconset::pack::probe(&mixed[..16]).1, 6);
    }
}
