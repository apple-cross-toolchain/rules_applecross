//! Assets.car (CoreUI's compiled catalog), as Xcode 27's actool writes it;
//! see docs/clean-room/actool.md.

use crate::bom::{Bom, Tree};

pub const ATTR_ELEMENT: u16 = 1;
pub const ATTR_PART: u16 = 2;
pub const ATTR_SIZE: u16 = 3;
/// The side an image is for: 4 a right-to-left language's, 5 a left-to-right
/// one's (`language-direction`).
pub const ATTR_DIRECTION: u16 = 4;
pub const ATTR_LAYER: u16 = 11;
pub const ATTR_APPEARANCE: u16 = 7;
pub const ATTR_DIMENSION1: u16 = 8;
pub const ATTR_DIMENSION2: u16 = 9;
pub const ATTR_SCALE: u16 = 12;
pub const ATTR_LOCALIZATION: u16 = 13;
pub const ATTR_IDIOM: u16 = 15;
pub const ATTR_SUBTYPE: u16 = 16;
pub const ATTR_IDENTIFIER: u16 = 17;
/// 0 for sRGB renditions, 1 for a wide-gamut image's 16-bit ones (P3).
pub const ATTR_GAMUT: u16 = 24;
pub const ATTR_DEPLOYMENT: u16 = 25;
pub const ATTR_GLYPH_WEIGHT: u16 = 26;
pub const ATTR_GLYPH_SIZE: u16 = 27;
/// A Metal GPU family class (iOS texture sets: 1 and 2, beside none).
pub const ATTR_GRAPHICS_CLASS: u16 = 23;

/// An idiom and its subtype (a watch's size, say), 0 for any.
pub type Device = (u16, u16);

/// Adds a device's attributes, those that aren't 0.
pub fn push_device(attrs: &mut Vec<(u16, u16)>, (idiom, subtype): Device) {
    if idiom != 0 {
        attrs.push((ATTR_IDIOM, idiom));
    }
    if subtype != 0 {
        attrs.push((ATTR_SUBTYPE, subtype));
    }
}

pub const IDIOM_PHONE: u16 = 1;
pub const IDIOM_PAD: u16 = 2;
/// CarPlay.
pub const IDIOM_CAR: u16 = 4;
pub const IDIOM_WATCH: u16 = 5;
/// The App Store's (`ios-marketing`) icon.
pub const IDIOM_MARKETING: u16 = 6;

pub const ELEMENT_ICON: u16 = 85;
pub const ELEMENT_PACKED: u16 = 9;
pub const PART_PACKED: u16 = 181;
pub const PART_MULTISIZED_IMAGE: u16 = 218;
pub const PART_ICON_IMAGE: u16 = 220;

pub const LAYOUT_ICON_IMAGE: u16 = 12;
const LAYOUT_INTERNAL_LINK: u16 = 1003;
const LAYOUT_PACKED_IMAGE: u16 = 1004;
const LAYOUT_MULTISIZED_IMAGE: u16 = 1010;

pub const STORAGE_VERSION: u32 = 17;

/// The libraries an Xcode's actool records it wrote with, by the Xcode's
/// version ("27.2"): CoreUI's version (the number and its project string),
/// and ImageIO's and CMPhoto's, which differ by platform. None for an Xcode
/// whose aren't known here.
pub struct LibraryVersions {
    pub coreui: u32,
    coreui_project: &'static str,
    imageio: fn(&str) -> &'static str,
    cmphoto: fn(&str) -> u32,
}

pub fn library_versions(version: &str) -> Option<LibraryVersions> {
    match version {
        // Xcode 27.0 (27A266a).
        "27.0" => Some(LibraryVersions {
            coreui: 1010,
            coreui_project: "1010",
            imageio: |_| "2851",
            cmphoto: |platform| if platform == "ios" { 219 } else { 218 },
        }),
        // Xcode 27.2 (27B52): ImageIO 2851.1.8 for iOS and macOS, 2851.1.7
        // for the others; CMPhoto 222 for all (its catalogs of every
        // platform).
        "27.2" => Some(LibraryVersions {
            coreui: 1011,
            coreui_project: "1011.4",
            imageio: |platform| if platform == "ios" || platform == "macosx" { "2851.1.8" } else { "2851.1.7" },
            cmphoto: |_| 222,
        }),
        // Xcode 27.3 (27C47): the same for every platform.
        "27.3" => Some(LibraryVersions {
            coreui: 1011,
            coreui_project: "1011.5",
            imageio: |_| "2851.2.5",
            cmphoto: |_| 225,
        }),
        _ => None,
    }
}

impl LibraryVersions {
    /// CARHEADER's main version string.
    pub fn main_version(&self) -> String {
        format!("@(#)PROGRAM:CoreUI  PROJECT:CoreUI-{} [LAR]", self.coreui_project)
    }

    /// The authoring tool recorded in the catalog's metadata.
    pub fn authoring_tool(&self, platform: &str) -> String {
        format!(
            "@(#)PROGRAM:CoreThemeDefinition  PROJECT:CoreThemeDefinition-664 [LAR] [IIO-{}][LAR] AppleJPEG[1][32]  CMPhoto[1][{}]] [IR-120(hw)]",
            (self.imageio)(platform),
            (self.cmphoto)(platform)
        )
    }
}

/// The library versions of the known Xcode nearest `version`: its own, or
/// for an Xcode not known here (accepted by main only when relaxed), 27.0's
/// for one before 27.2, 27.2's for one before 27.3 and 27.3's for any later.
pub fn nearest_library_versions(version: &str) -> LibraryVersions {
    library_versions(version).unwrap_or_else(|| {
        let mut parts = version.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
        let (major, minor) = (parts.next().unwrap_or(0), parts.next().unwrap_or(0));
        let nearest = match (major, minor) {
            v if v < (27, 2) => "27.0",
            v if v < (27, 3) => "27.2",
            _ => "27.3",
        };
        library_versions(nearest).expect("27.0, 27.2 and 27.3 are known")
    })
}

/// The version in an Xcode's identity: "27.2" of "Xcode 27.2 (27B52)".
pub fn xcode_version(xcode: &str) -> &str {
    xcode.strip_prefix("Xcode ").and_then(|v| v.split(' ').next()).unwrap_or("")
}

/// A rendition: its key attributes and its CSI value.
pub struct Rendition {
    pub attrs: Vec<(u16, u16)>,
    pub csi: Vec<u8>,
}

impl Rendition {
    /// Whether it holds a data set's file (pixel format `DATA`).
    pub fn is_data(&self) -> bool {
        self.csi.get(24..28) == Some(b"ATAD")
    }

    /// A texture set's description or level (layouts 1007 and 1008).
    pub fn is_texture_set(&self) -> bool {
        matches!(self.csi.get(36..38), Some([0xef, 0x03]) | Some([0xf0, 0x03]))
    }

    /// A data set's file (layout 1000), as opposed to the other renditions
    /// stored as data (an Icon Composer document's stacks and groups).
    pub fn is_data_set(&self) -> bool {
        self.csi.get(36..38) == Some(&1000u16.to_le_bytes()[..])
    }
}

pub struct Facet {
    pub name: String,
    pub attrs: Vec<(u16, u16)>,
}

pub struct Catalog {
    /// Attributes of the key format, in order.
    pub key_format: Vec<u16>,
    pub facets: Vec<Facet>,
    /// Appearance names and values; macOS catalogs have no table of them.
    pub appearances: Vec<(String, u16)>,
    /// CARHEADER's schema version and key semantics: 2 and 2 for iOS and
    /// its kin, 2 and 1 for macOS, 1 and 4 for visionOS.
    pub schema_version: u32,
    pub key_semantics: u32,
    pub renditions: Vec<Rendition>,
    /// "Xcode 27.2 (27B52)": an Xcode library_versions knows, or (relaxed)
    /// one recorded with the nearest known Xcode's library versions.
    pub xcode: String,
    pub deployment_target: String,
    pub platform: String,
}

fn fixed(s: &str, n: usize) -> Vec<u8> {
    let mut b = s.as_bytes().to_vec();
    b.resize(n, 0);
    b
}

fn le32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn le16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

impl Catalog {
    fn key(&self, r: &Rendition) -> Vec<u8> {
        let mut k = Vec::with_capacity(self.key_format.len() * 2);
        for a in &self.key_format {
            let v = r.attrs.iter().find(|(x, _)| x == a).map_or(0, |p| p.1);
            le16(&mut k, v);
        }
        k
    }

    /// Whether BITMAPKEYS' order is established for this catalog: by the
    /// number of identifiers (cf::hash::number_table_order).
    pub fn bitmap_key_order_established(&self) -> bool {
        let mut ids: Vec<u16> = Vec::new();
        for r in &self.renditions {
            let id = r.attrs.iter().find(|a| a.0 == ATTR_IDENTIFIER).map_or(0, |a| a.1);
            if id != 0 && !ids.contains(&id) {
                ids.push(id);
            }
        }
        cf::hash::number_table_order_established(ids.len())
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>, String> {
        // Two names whose identifiers are alike: the catalog's named sets
        // get Xcode's replacements up front (main.rs assign_identifiers);
        // names outside that pass (an Icon Composer document's layers) are
        // refused rather than written with both alike.
        let mut seen: Vec<(u16, &str)> = Vec::new();
        for f in &self.facets {
            if let Some(id) = f.attrs.iter().find(|a| a.0 == ATTR_IDENTIFIER).map(|a| a.1) {
                // One name in 65,536 has the identifier 0, of whatever kind of asset.
                if id == 0 {
                    let what = format!("the name \"{}\" has the identifier 0, for which Xcode leaves some assets' names out of the catalog and gives others a number that changes from run to run", f.name);
                    if !crate::relaxed("ACTOOL_IDENTIFIER") {
                        return Err(format!("{what}: this isn't supported by this actool; another name for the asset avoids it"));
                    }
                    crate::threads::say(format!("warning: {what}: another name for the asset avoids it"));
                }
                match seen.iter().find(|s| s.0 == id) {
                    Some((_, other)) if *other != f.name => {
                        return Err(format!("the names \"{other}\" and \"{}\" share an identifier, for which Xcode gives one of them another by a rule not established for this actool", f.name));
                    }
                    Some(_) => {}
                    None => seen.push((id, &f.name)),
                }
            }
        }
        let mut bom = Bom::new();
        let header = bom.alloc(Vec::new());
        let mut renditions_tree = Tree::reserve(&mut bom, 4096, false);
        let mut facets_tree = Tree::reserve(&mut bom, 4096, false);
        let mut appearances_tree = (!self.appearances.is_empty()).then(|| Tree::reserve(&mut bom, 4096, false));

        for (name, value) in &self.appearances {
            let k = bom.alloc(name.as_bytes().to_vec());
            let v = bom.alloc(value.to_le_bytes().to_vec());
            if let Some(t) = appearances_tree.as_mut() {
                t.insert(&mut bom, k, v, name.as_bytes().to_vec())?;
            }
        }
        let mut facets: Vec<&Facet> = self.facets.iter().collect();
        facets.sort_by(|a, b| a.name.as_bytes().cmp(b.name.as_bytes()));
        // Of a colour set and an image or data set named alike, the other's
        // facet is written, whichever comes first (12 catalogs; `SD010`).
        let colour = |f: &Facet| f.attrs.contains(&(ATTR_PART, PART_COLOR));
        let other: std::collections::HashSet<&str> = facets.iter().filter(|f| !colour(f)).map(|f| f.name.as_str()).collect();
        facets.retain(|f| !colour(f) || !other.contains(f.name.as_str()));
        if let Some(two) = facets.windows(2).find(|w| w[0].name == w[1].name) {
            return Err(format!("assets of different kinds named alike (\"{}\") are not supported by this actool", two[0].name));
        }
        for f in facets {
            let k = bom.alloc(f.name.as_bytes().to_vec());
            let mut v = Vec::new();
            le16(&mut v, 0); // hotspot x
            le16(&mut v, 0); // hotspot y
            le16(&mut v, f.attrs.len() as u16);
            for (a, x) in &f.attrs {
                le16(&mut v, *a);
                le16(&mut v, *x);
            }
            let vi = bom.alloc(v);
            facets_tree.insert(&mut bom, k, vi, f.name.as_bytes().to_vec())?;
        }

        let mut kf = b"tmfk".to_vec();
        le32(&mut kf, 0);
        le32(&mut kf, self.key_format.len() as u32);
        for a in &self.key_format {
            le32(&mut kf, *a as u32);
        }
        let key_format = bom.alloc(kf);

        // Renditions are allocated as a balanced tree of their keys, sorted
        // by value, is walked in preorder: the middle one (the upper of two),
        // then each half; the tree lists them sorted as bytes
        // (docs/clean-room/actool.md).
        let values = |r: &Rendition| -> Vec<u16> { self.key_format.iter().map(|a| r.attrs.iter().find(|(x, _)| x == a).map_or(0, |p| p.1)).collect() };
        let mut sorted: Vec<&Rendition> = self.renditions.iter().collect();
        sorted.sort_by_key(|r| values(r));
        let mut allocated_ids: Vec<u16> = Vec::new();
        let mut pending = vec![(0, sorted.len())];
        while let Some((lo, hi)) = pending.pop() {
            if lo >= hi {
                continue;
            }
            let mid = lo + (hi - lo) / 2;
            let id = sorted[mid].attrs.iter().find(|a| a.0 == ATTR_IDENTIFIER).map_or(0, |a| a.1);
            if !allocated_ids.contains(&id) {
                allocated_ids.push(id);
            }
            let key = self.key(sorted[mid]);
            let k = bom.alloc(key.clone());
            let v = bom.alloc(sorted[mid].csi.clone());
            renditions_tree.insert(&mut bom, k, v, key)?;
            pending.push((mid + 1, hi));
            pending.push((lo, mid));
        }

        let mut meta = b"META".to_vec();
        meta.extend(fixed("", 256));
        meta.extend(fixed(&self.deployment_target, 256));
        meta.extend(fixed(&self.platform, 256));
        let versions = nearest_library_versions(xcode_version(&self.xcode));
        meta.extend(fixed(&versions.authoring_tool(&self.platform), 256));
        let extended = bom.alloc(meta);

        let mut bitmap_tree = Tree::reserve(&mut bom, 1024, true);
        let mut identifiers: Vec<u16> = Vec::new();
        for r in &self.renditions {
            let id = r.attrs.iter().find(|a| a.0 == ATTR_IDENTIFIER).map_or(0, |a| a.1);
            // Atlases have no identifier and no bitmap key.
            if id != 0 && !identifiers.contains(&id) {
                identifiers.push(id);
            }
        }
        // Their values are allocated in the order a table of the
        // identifiers enumerates (cf::hash::number_table_order), filled in
        // the order their renditions were first allocated; the tree lists
        // them in order.
        let filled: Vec<i64> = allocated_ids.iter().filter(|&&i| i != 0).map(|&i| i as i64).collect();
        let order: Vec<u16> = cf::hash::number_table_order(&filled).into_iter().map(|i| filled[i] as u16).filter(|&i| i != 0).collect();
        for id in order {
            let mut v = Vec::new();
            le32(&mut v, 1);
            le32(&mut v, 0);
            le32(&mut v, 4 + 4 * self.key_format.len() as u32);
            le32(&mut v, self.key_format.len() as u32);
            for a in &self.key_format {
                let tracked = matches!(*a, ATTR_LOCALIZATION | ATTR_DIRECTION | ATTR_SCALE | ATTR_IDIOM | ATTR_SUBTYPE | ATTR_DIMENSION2 | ATTR_DIMENSION1 | ATTR_SIZE | ATTR_LAYER | ATTR_GAMUT | ATTR_DEPLOYMENT | ATTR_GLYPH_WEIGHT | ATTR_GLYPH_SIZE | ATTR_GRAPHICS_CLASS);
                let mask = if tracked {
                    self.renditions
                        .iter()
                        .filter(|r| r.attrs.iter().any(|x| x.0 == ATTR_IDENTIFIER && x.1 == id))
                        .map(|r| {
                            let v = r.attrs.iter().find(|x| x.0 == *a).map_or(0, |x| x.1);
                            1u32 << if *a == ATTR_SUBTYPE { subtype_bit(v) } else { v as u32 }
                        })
                        .fold(0, |m, b| m | b)
                } else {
                    0xffff_ffff
                };
                le32(&mut v, mask);
            }
            let vi = bom.alloc(v);
            bitmap_tree.insert(&mut bom, id as u32, vi, Vec::new())?;
        }

        let mut h = b"RATC".to_vec();
        le32(&mut h, versions.coreui);
        le32(&mut h, STORAGE_VERSION);
        le32(&mut h, 0); // storage timestamp
        le32(&mut h, self.renditions.len() as u32);
        h.extend(fixed(&versions.main_version(), 128));
        h.extend(fixed(&format!("{} via AssetCatalogAgent-AssetRuntime", self.xcode), 256));
        h.extend([0u8; 16]); // uuid
        le32(&mut h, 0); // associated checksum
        le32(&mut h, self.schema_version);
        le32(&mut h, 1); // color space
        le32(&mut h, self.key_semantics);
        bom.set(header, h);

        renditions_tree.finish(&mut bom)?;
        facets_tree.finish(&mut bom)?;
        if let Some(t) = &appearances_tree {
            t.finish(&mut bom)?;
        }
        bitmap_tree.finish(&mut bom)?;

        bom.var("CARHEADER", header);
        bom.var("RENDITIONS", renditions_tree.header);
        bom.var("FACETKEYS", facets_tree.header);
        if let Some(t) = &appearances_tree {
            bom.var("APPEARANCEKEYS", t.header);
        }
        bom.var("KEYFORMAT", key_format);
        bom.var("EXTENDED_METADATA", extended);
        bom.var("BITMAPKEYS", bitmap_tree.header);
        Ok(bom.to_bytes())
    }
}

/// CSI ("ISTC") header fields.
pub struct CsiHeader<'a> {
    pub flags: u32,
    pub width: u32,
    pub height: u32,
    pub scale: u32,
    pub pixel_format: &'a [u8; 4],
    pub color_space: u32,
    pub layout: u16,
    pub name: &'a str,
}

fn tlv(out: &mut Vec<u8>, kind: u32, data: &[u8]) {
    le32(out, kind);
    le32(out, data.len() as u32);
    out.extend_from_slice(data);
}

fn csi(h: &CsiHeader, tlvs: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut out = b"ISTC".to_vec();
    le32(&mut out, 1);
    le32(&mut out, h.flags);
    le32(&mut out, h.width);
    le32(&mut out, h.height);
    le32(&mut out, h.scale);
    out.extend_from_slice(h.pixel_format);
    le32(&mut out, h.color_space);
    le32(&mut out, 0); // modification time
    le16(&mut out, h.layout);
    le16(&mut out, 0);
    // At most 127 bytes of the name, whatever characters they end in, then
    // zeros (34 names of 118 to 140).
    let name = h.name.as_bytes();
    let mut field = name[..name.len().min(127)].to_vec();
    field.resize(128, 0);
    out.extend(field);
    le32(&mut out, tlvs.len() as u32);
    le32(&mut out, 1); // bitmap count
    le32(&mut out, 0);
    le32(&mut out, payload.len() as u32);
    out.extend_from_slice(tlvs);
    out.extend_from_slice(payload);
    out
}


/// Bitmaps smaller than this are one LZFSE stream (MLEC version 2).
const CHUNKED_FROM: usize = 16384;

/// Bytes per row of a rendition's bitmap: 32-byte aligned.
pub fn stride(width: usize) -> usize {
    (width * 4).div_ceil(32) * 32
}

/// How a `dmp2` rendition's pixels are stored.
#[derive(Clone, Copy, PartialEq)]
pub enum Pixels {
    /// Premultiplied BGRA (colour space 1, sRGB).
    Bgra,
    /// Grey and alpha, GA8 (colour space 2).
    Gray,
    /// Premultiplied extended-sRGB half floats, RGBA (colour space 4): a
    /// wide-gamut image's 16-bit rendition.
    Half,
}

impl Pixels {
    fn format(self) -> (&'static [u8; 4], u32) {
        match self {
            Pixels::Bgra => (b"BGRA", 1),
            Pixels::Gray => (b" 8AG", 2),
            Pixels::Half => (b"WBGR", 4),
        }
    }

    /// Bytes per row, rounded up to 32: four a pixel, eight for half
    /// floats, and one for an opaque GA8 image.
    fn row(self, width: u32, opaque: bool) -> u32 {
        let bytes = match self {
            Pixels::Gray if opaque => width as usize,
            Pixels::Half => 8 * width as usize,
            _ => 4 * width as usize,
        };
        (bytes.div_ceil(32) * 32) as u32
    }
}

/// A subtype's bit in BITMAPKEYS: an index into CoreUI's list of subtypes,
/// known for these.
pub fn subtype_bit(subtype: u16) -> u32 {
    match subtype {
        0 => 0,
        320 => 8,
        384 => 9,
        340 => 13,
        390 => 14,
        1792 => 16,
        430 => 23,
        484 => 24,
        502 => 28,
        other => panic!("subtype {other} has no known BITMAPKEYS bit"),
    }
}

/// The chunks of a bitmap of `bytes` that is stored in chunks: as many as it
/// has 8 KiB, to the nearest, a half up, two or three (2.32 of them two, 2.53
/// three; grey ones 2.38 two, 2.5 three: 38 sizes).
fn chunk_count(bytes: usize) -> usize {
    ((bytes + 4096) / 8192).clamp(2, 3)
}

/// The payload of an LZFSE-compressed ARGB rendition: an MLEC header and
/// one LZFSE stream, or for larger bitmaps one KCBC chunk per group of rows,
/// each its own LZFSE stream. `bgra` rows are `stride` bytes. From 16 KiB
/// the bitmap is in chunks ([`chunk_count`]), each a whole number of rows,
/// the remainder in one more.
fn lzfse_bitmap(bgra: &[u8], stride: usize, height: usize, versions: MlecVersions) -> Vec<u8> {
    let bytes = stride * height;
    let chunks = if bytes < CHUNKED_FROM { 1 } else { chunk_count(bytes) };
    lzfse_bitmap_chunks(bgra, stride, height, versions, chunks)
}

/// A grey (GA8) bitmap's: in chunks from 8 KiB.
fn lzfse_gray_bitmap(ga: &[u8], row: usize, height: usize, versions: MlecVersions) -> Vec<u8> {
    let bytes = row * height;
    lzfse_bitmap_chunks(ga, row, height, versions, if bytes < 8192 { 1 } else { chunk_count(bytes) })
}

/// [`lzfse_bitmap`] in `chunks` chunks, one a single stream.
fn lzfse_bitmap_chunks(bgra: &[u8], stride: usize, height: usize, versions: MlecVersions, chunks: usize) -> Vec<u8> {
    let mut out = b"MLEC".to_vec();
    if chunks == 1 {
        let data = lzfse::encode_stream(&bgra[..stride * height]);
        le32(&mut out, versions.single);
        le32(&mut out, 4); // LZFSE
        le32(&mut out, data.len() as u32);
        out.extend_from_slice(&data);
        return out;
    }
    let per = std::cmp::max(1, height / chunks);
    let version = versions.chunked;
    let mut chunks = Vec::new();
    let mut y = 0;
    while y < height {
        let rows = std::cmp::min(per, height - y);
        chunks.push((rows, lzfse::encode_stream(&bgra[y * stride..(y + rows) * stride])));
        y += rows;
    }
    le32(&mut out, version);
    le32(&mut out, 4); // LZFSE
    le32(&mut out, chunks.len() as u32);
    for (rows, data) in chunks {
        out.extend_from_slice(b"KCBC");
        le32(&mut out, 0);
        le32(&mut out, 0);
        le32(&mut out, rows as u32);
        le32(&mut out, data.len() as u32);
        out.extend_from_slice(&data);
    }
    out
}

/// A texture level's bitmap (layout 1008): raw (MLEC method 0) under 1024
/// pixels (32x24 raw, 32x32 not, RGBA and ASTC alike); from there an RGBA
/// level is one LZFSE stream (version 0) under 16 KiB and chunked (version
/// 1) from there, as other bitmaps are, and an ASTC level always one
/// stream (Xcode's Metal Game template and probes, 1x1 to 1024x1024).
pub fn texture_bitmap(data: &[u8], row: usize, width: usize, height: usize, astc: bool) -> Vec<u8> {
    if width * height < 1024 {
        let mut out = b"MLEC".to_vec();
        le32(&mut out, 0);
        le32(&mut out, 0);
        le32(&mut out, data.len() as u32);
        out.extend_from_slice(data);
        return out;
    }
    let versions = MlecVersions { single: 0, chunked: 1 };
    let rows = data.len() / row;
    if astc {
        lzfse_bitmap_chunks(data, row, rows, versions, 1)
    } else {
        lzfse_bitmap(data, row, rows, versions)
    }
}

/// A texture's description (layout 1007): its size, named after the set,
/// scale 0, colour space 1; `tlvs` its interpretation and `payload` its
/// RTXT list of levels.
pub fn texture_set_csi(name: &str, width: u32, height: u32, tlvs: &[u8], payload: &[u8]) -> Vec<u8> {
    csi(&CsiHeader { flags: 0, width, height, scale: 0, pixel_format: b"BGRA", color_space: 1, layout: 1007, name }, tlvs, payload)
}

/// A texture's level (layout 1008): its size, named after its PNG, scale
/// 100, colour space 0.
pub fn texture_level_csi(name: &str, width: u32, height: u32, tlvs: &[u8], payload: &[u8]) -> Vec<u8> {
    csi(&CsiHeader { flags: 0, width, height, scale: 100, pixel_format: b"BGRA", color_space: 0, layout: 1008, name }, tlvs, payload)
}

/// Pads tightly packed BGRA rows to the rendition stride.
pub fn padded(bgra: &[u8], width: usize, height: usize) -> Vec<u8> {
    let s = stride(width);
    let mut out = vec![0u8; s * height];
    for y in 0..height {
        out[y * s..y * s + width * 4].copy_from_slice(&bgra[y * width * 4..(y + 1) * width * 4]);
    }
    out
}

/// An app icon's image at one size (part 220), at `scale`.
/// MLEC's versions for a bitmap in one stream and in chunks. An iOS icon's
/// say whether it is opaque (2 and 3) or not (0 and 1); a macOS catalog's
/// chunks are 1 (docs/clean-room/actool.md).
#[derive(Clone, Copy)]
pub struct MlecVersions {
    pub single: u32,
    pub chunked: u32,
}

impl MlecVersions {
    pub fn for_platform(platform: &str) -> MlecVersions {
        MlecVersions { single: 2, chunked: if platform == "macosx" { 1 } else { 3 } }
    }

    pub fn opacity(opaque: bool) -> MlecVersions {
        if opaque { MlecVersions { single: 2, chunked: 3 } } else { MlecVersions { single: 0, chunked: 1 } }
    }
}

pub fn icon_image_csi(name: &str, width: u32, height: u32, scale: u32, bgra: &[u8], versions: MlecVersions) -> Vec<u8> {
    let t = icon_image_tlvs(width, height, stride(width as usize));
    let payload = icon_bitmap::<4>(&padded(bgra, width as usize, height as usize), stride(width as usize), width as usize, height as usize, versions);
    csi(&CsiHeader { flags: 0, width, height, scale: scale * 100, pixel_format: b"BGRA", color_space: 1, layout: LAYOUT_ICON_IMAGE, name }, &t, &payload)
}

/// An icon's 16-bit rendition (a wide-gamut image's, gamut 1): `halves`
/// premultiplied extended-sRGB half floats, RGBA, top row first.
pub fn icon_image16_csi(name: &str, width: u32, height: u32, scale: u32, halves: &[u16], versions: MlecVersions) -> Vec<u8> {
    let row = Pixels::Half.row(width, false) as usize;
    let t = icon_image_tlvs(width, height, row);
    let rows = half_rows(halves, width as usize, height as usize, row);
    let payload = lzfse_bitmap(&rows, row, height as usize, versions);
    let (pixel_format, color_space) = Pixels::Half.format();
    csi(&CsiHeader { flags: 0, width, height, scale: scale * 100, pixel_format, color_space, layout: LAYOUT_ICON_IMAGE, name }, &t, &payload)
}

/// An icon atlas's 16-bit counterpart (gamut 1): `halves` its pixels, as
/// [`icon_image16_csi`]'s, rows bottom-up as the 8-bit atlas's.
pub fn packed16_csi(name: &str, width: u32, height: u32, scale: u32, halves: &[u16], versions: MlecVersions) -> Vec<u8> {
    let row = Pixels::Half.row(width, false) as usize;
    let mut t = Vec::new();
    let mut slices = Vec::new();
    for v in [1u32, 0, 0, 0, 0] {
        le32(&mut slices, v);
    }
    tlv(&mut t, 0x3e9, &slices);
    composition(&mut t);
    tlv(&mut t, 0x3ee, &1u32.to_le_bytes());
    tlv(&mut t, 0x3ef, &(row as u32).to_le_bytes());
    let rows = half_rows(halves, width as usize, height as usize, row);
    let payload = lzfse_bitmap(&rows, row, height as usize, versions);
    let (pixel_format, color_space) = Pixels::Half.format();
    csi(&CsiHeader { flags: 0, width, height, scale: scale * 100, pixel_format, color_space, layout: LAYOUT_PACKED_IMAGE, name }, &t, &payload)
}

/// Half-float pixels as little-endian rows of `row` bytes.
fn half_rows(halves: &[u16], width: usize, height: usize, row: usize) -> Vec<u8> {
    let mut out = vec![0u8; row * height];
    for y in 0..height {
        for (i, h) in halves[y * width * 4..(y + 1) * width * 4].iter().enumerate() {
            out[y * row + 2 * i..y * row + 2 * i + 2].copy_from_slice(&h.to_le_bytes());
        }
    }
    out
}

/// An icon's or an icon atlas's bitmap: LZFSE as [`lzfse_bitmap`], but under
/// 4 KiB run-length coded, or, where that is no shorter, its rows as they
/// are (method 0). 78 catalogs of icons of 20 to 120 pixels, colour and grey,
/// opaque and not, stored on their own or as an atlas's only one: 3,840
/// bytes (a grey icon of 40 pixels) are run-length coded and 4,096 (a colour
/// one of 29 in an atlas of 32) are LZFSE; a grey icon whose coding is as
/// long as its rows is stored as it is, one 2 bytes shorter coded.
fn icon_bitmap<const BPP: usize>(rows: &[u8], stride: usize, width: usize, height: usize, versions: MlecVersions) -> Vec<u8> {
    if stride * height >= 4096 {
        return if BPP == 2 { lzfse_gray_bitmap(rows, stride, height, versions) } else { lzfse_bitmap(rows, stride, height, versions) };
    }
    let coded = rle_bitmap::<BPP>(rows, stride, width, height, versions.single);
    if coded.len() - 16 < stride * height {
        return coded;
    }
    let mut out = b"MLEC".to_vec();
    for v in [versions.single, 0, (stride * height) as u32] {
        le32(&mut out, v);
    }
    out.extend_from_slice(&rows[..stride * height]);
    out
}

/// MLEC method 1: after the length, the pixel
/// format (4, BGRA; 3, GA8), width, height and each row's offset (from the format),
/// then each row's runs: a count with the top bit set and one pixel, or a
/// count of literal pixels. A row equal to the one above shares its runs.
/// A run is taken where it spans more bytes than its pixel and two counts
/// (4 pixels and up, 6 grey ones); shorter ones are literal.
fn rle_bitmap<const BPP: usize>(rows: &[u8], stride: usize, width: usize, height: usize, version: u32) -> Vec<u8> {
    let header = 12 + 4 * height;
    let mut offsets = Vec::with_capacity(height);
    let mut data = Vec::new();
    let mut previous: Option<(&[u8], u32)> = None;
    for y in 0..height {
        let row = &rows[y * stride..y * stride + width * BPP];
        if let Some((above, offset)) = previous {
            if above == row {
                offsets.push(offset);
                continue;
            }
        }
        let offset = (header + data.len()) as u32;
        offsets.push(offset);
        previous = Some((row, offset));
        let pixel = |x: usize| &row[x * BPP..(x + 1) * BPP];
        let mut literal = Vec::new();
        let flush = |data: &mut Vec<u8>, literal: &mut Vec<u8>| {
            if !literal.is_empty() {
                le32(data, (literal.len() / BPP) as u32);
                data.append(literal);
            }
        };
        let mut x = 0;
        while x < width {
            let n = (x..width).take_while(|&i| pixel(i) == pixel(x)).count();
            if n * BPP > BPP + 8 {
                flush(&mut data, &mut literal);
                le32(&mut data, 0x8000_0000 | n as u32);
                data.extend_from_slice(pixel(x));
                x += n;
            } else {
                literal.extend_from_slice(pixel(x));
                x += 1;
            }
        }
        flush(&mut data, &mut literal);
    }
    let mut body = Vec::new();
    for v in [if BPP == 2 { 3 } else { 4 }, width as u32, height as u32] {
        le32(&mut body, v);
    }
    for o in offsets {
        le32(&mut body, o);
    }
    body.extend_from_slice(&data);
    let mut out = b"MLEC".to_vec();
    for v in [version, 1, body.len() as u32] {
        le32(&mut out, v);
    }
    out.extend_from_slice(&body);
    out
}

/// A grey icon image: premultiplied grey and alpha (GA8, colour space 2),
/// each row 32-byte aligned, coded as a BGRA one is.
pub fn icon_image_gray_csi(name: &str, width: u32, height: u32, scale: u32, ga: &[u8], versions: MlecVersions) -> Vec<u8> {
    let (w, h) = (width as usize, height as usize);
    let row = (w * 2).div_ceil(32) * 32;
    let mut rows = vec![0u8; row * h];
    for y in 0..h {
        rows[y * row..y * row + w * 2].copy_from_slice(&ga[y * w * 2..(y + 1) * w * 2]);
    }
    let t = icon_image_tlvs(width, height, row);
    let payload = icon_bitmap::<2>(&rows, row, w, h, versions);
    let (pixel_format, color_space) = Pixels::Gray.format();
    csi(&CsiHeader { flags: 0, width, height, scale: scale * 100, pixel_format, color_space, layout: LAYOUT_ICON_IMAGE, name }, &t, &payload)
}

/// An opaque grey icon image in halves (GA16, colour space 6), the 16-bit
/// one beside [`icon_image_gray_csi`]'s: `halves` one grey a pixel.
pub fn icon_image_gray16_csi(name: &str, width: u32, height: u32, scale: u32, halves: &[u16], versions: MlecVersions) -> Vec<u8> {
    let (w, h) = (width as usize, height as usize);
    let row = stride(w);
    let mut rows = vec![0u8; row * h];
    for (to, from) in rows.chunks_exact_mut(row).zip(halves.chunks_exact(w)) {
        for (to, grey) in to.chunks_exact_mut(4).zip(from) {
            to[..2].copy_from_slice(&grey.to_le_bytes());
            to[2..].copy_from_slice(&0x3C00u16.to_le_bytes());
        }
    }
    let t = icon_image_tlvs(width, height, row);
    let payload = lzfse_bitmap(&rows, row, h, versions);
    csi(&CsiHeader { flags: 0, width, height, scale: scale * 100, pixel_format: b"61AG", color_space: 6, layout: LAYOUT_ICON_IMAGE, name }, &t, &payload)
}

/// An icon image's TLVs: slices, metrics, composition, 0x3ee and the
/// bytes per row.
fn icon_image_tlvs(width: u32, height: u32, bytes_per_row: usize) -> Vec<u8> {
    let mut t = Vec::new();
    let mut slices = Vec::new();
    for v in [1u32, 0, 0, width, height] {
        le32(&mut slices, v);
    }
    tlv(&mut t, 0x3e9, &slices);
    let mut metrics = Vec::new();
    for v in [1u32, 0, 0, 0, 0, width, height] {
        le32(&mut metrics, v);
    }
    tlv(&mut t, 0x3eb, &metrics);
    let mut composition = Vec::new();
    le32(&mut composition, 0);
    composition.extend_from_slice(&1.0f32.to_le_bytes());
    tlv(&mut t, 0x3ec, &composition);
    tlv(&mut t, 0x3ee, &1u32.to_le_bytes());
    tlv(&mut t, 0x3ef, &(bytes_per_row as u32).to_le_bytes());
    t
}

/// A packed atlas (element 9, part 181): `bgra` is already flipped and
/// padded to the stride.
pub fn packed_csi(name: &str, width: u32, height: u32, scale: u32, bgra: &[u8], versions: MlecVersions) -> Vec<u8> {
    let mut t = Vec::new();
    let mut slices = Vec::new();
    for v in [1u32, 0, 0, 0, 0] {
        le32(&mut slices, v);
    }
    tlv(&mut t, 0x3e9, &slices);
    let mut composition = Vec::new();
    le32(&mut composition, 0);
    composition.extend_from_slice(&1.0f32.to_le_bytes());
    tlv(&mut t, 0x3ec, &composition);
    tlv(&mut t, 0x3ee, &1u32.to_le_bytes());
    let s = stride(width as usize);
    tlv(&mut t, 0x3ef, &(s as u32).to_le_bytes());
    let payload = icon_bitmap::<4>(bgra, s, width as usize, height as usize, versions);
    csi(&CsiHeader { flags: 0, width, height, scale: scale * 100, pixel_format: b"BGRA", color_space: 1, layout: LAYOUT_PACKED_IMAGE, name }, &t, &payload)
}

/// An icon atlas of grey icons: GA8 rows, each 32-byte aligned, as a grey
/// icon's are.
pub fn packed_gray_csi(name: &str, width: u32, height: u32, scale: u32, ga: &[u8], row: usize, versions: MlecVersions) -> Vec<u8> {
    let mut t = Vec::new();
    let mut slices = Vec::new();
    for v in [1u32, 0, 0, 0, 0] {
        le32(&mut slices, v);
    }
    tlv(&mut t, 0x3e9, &slices);
    composition(&mut t);
    tlv(&mut t, 0x3ee, &1u32.to_le_bytes());
    tlv(&mut t, 0x3ef, &(row as u32).to_le_bytes());
    let payload = icon_bitmap::<2>(ga, row, width as usize, height as usize, versions);
    let (pixel_format, color_space) = Pixels::Gray.format();
    csi(&CsiHeader { flags: 0, width, height, scale: scale * 100, pixel_format, color_space, layout: LAYOUT_PACKED_IMAGE, name }, &t, &payload)
}

/// An image set's atlas (layout 1004), its `dmp2` payload given: BGRA, or
/// for greyscale images GA8 (rows a byte a pixel when `opaque`).
pub fn packed_dmp2_csi(name: &str, width: u32, height: u32, scale: u32, pixels: Pixels, opaque: bool, payload: &[u8]) -> Vec<u8> {
    let mut t = Vec::new();
    let mut slices = Vec::new();
    for v in [1u32, 0, 0, 0, 0] {
        le32(&mut slices, v);
    }
    tlv(&mut t, 0x3e9, &slices);
    composition(&mut t);
    tlv(&mut t, 0x3ee, &1u32.to_le_bytes());
    tlv(&mut t, 0x3ef, &pixels.row(width, opaque).to_le_bytes());
    let (pixel_format, color_space) = pixels.format();
    csi(&CsiHeader { flags: 0, width, height, scale: scale * 100, pixel_format, color_space, layout: LAYOUT_PACKED_IMAGE, name }, &t, payload)
}

/// An image stored in an atlas (layout 1003): its rectangle there and the
/// atlas's key (attribute, value) in attribute order.
pub fn link_csi(name: &str, rect: (u32, u32, u32, u32), scale: u32, atlas: &[(u16, u16)]) -> Vec<u8> {
    link_csi_flags(name, rect, scale, 0, atlas)
}

/// A link with CSI flags given: an image set's rendering intent.
pub fn link_csi_flags(name: &str, rect: (u32, u32, u32, u32), scale: u32, flags: u32, atlas: &[(u16, u16)]) -> Vec<u8> {
    link_csi_format(name, rect, scale, flags, Pixels::Bgra, atlas, None)
}

/// A resizable image's layout and slices (x, y from the bottom, width and
/// height), in its rendition's 0x3e9 TLV in place of the whole image.
pub struct Slicing {
    pub layout: u16,
    pub slices: Vec<[u32; 4]>,
}

/// The 0x3e9 TLV: the slice count and rectangles, the whole image or
/// `slicing`'s.
fn slices_tlv(t: &mut Vec<u8>, width: u32, height: u32, slicing: Option<&Slicing>) {
    let mut slices = Vec::new();
    match slicing {
        None => [1u32, 0, 0, width, height].iter().for_each(|v| le32(&mut slices, *v)),
        Some(s) => {
            le32(&mut slices, s.slices.len() as u32);
            s.slices.iter().flatten().for_each(|v| le32(&mut slices, *v));
        }
    }
    tlv(t, 0x3e9, &slices);
}

/// The same for an image of other pixels, its atlas's, and its slices when
/// it is resizable.
#[allow(clippy::too_many_arguments)]
pub fn link_csi_format(name: &str, rect: (u32, u32, u32, u32), scale: u32, flags: u32, pixels: Pixels, atlas: &[(u16, u16)], slicing: Option<&Slicing>) -> Vec<u8> {
    link_csi_layout(name, rect, scale, flags, pixels, atlas, slicing, slicing.map_or(LAYOUT_ICON_IMAGE, |s| s.layout))
}

/// The same with the image's own layout given: a symbol's bitmap's is 0
/// (probes).
#[allow(clippy::too_many_arguments)]
pub fn link_csi_layout(name: &str, rect: (u32, u32, u32, u32), scale: u32, flags: u32, pixels: Pixels, atlas: &[(u16, u16)], slicing: Option<&Slicing>, own: u16) -> Vec<u8> {
    let (x, y, w, h) = rect;
    let mut t = Vec::new();
    slices_tlv(&mut t, w, h, slicing);
    let mut metrics = Vec::new();
    for v in [1u32, 0, 0, 0, 0, w, h] {
        le32(&mut metrics, v);
    }
    tlv(&mut t, 0x3eb, &metrics);
    let mut link = b"KLNI".to_vec();
    for v in [0u32, x, y, w, h] {
        le32(&mut link, v);
    }
    // The image's own layout: a resizable one's, else 12 (`own`).
    le16(&mut link, own);
    // By attribute, but an appearance last (one probe).
    let mut key: Vec<(u16, u16)> = atlas.iter().copied().filter(|a| a.1 != 0).collect();
    key.sort_by_key(|a| (a.0 == ATTR_APPEARANCE, a.0));
    le32(&mut link, 4 * key.len() as u32 + 4);
    for (a, v) in key {
        le16(&mut link, a);
        le16(&mut link, v);
    }
    le32(&mut link, 0);
    tlv(&mut t, 0x3f2, &link);
    let mut composition = Vec::new();
    le32(&mut composition, 0);
    composition.extend_from_slice(&1.0f32.to_le_bytes());
    tlv(&mut t, 0x3ec, &composition);
    tlv(&mut t, 0x3ee, &1u32.to_le_bytes());
    let (pixel_format, color_space) = pixels.format();
    csi(&CsiHeader { flags, width: w, height: h, scale: scale * 100, pixel_format, color_space, layout: LAYOUT_INTERNAL_LINK, name }, &t, &[])
}

/// An app icon's index of its sizes (part 218).
pub fn multisized_csi(name: &str, sizes: &[(u32, u32, u32)]) -> Vec<u8> {
    let mut t = Vec::new();
    let mut composition = Vec::new();
    le32(&mut composition, 0);
    composition.extend_from_slice(&0.0f32.to_le_bytes());
    tlv(&mut t, 0x3ec, &composition);
    tlv(&mut t, 0x3ee, &1u32.to_le_bytes());
    let mut payload = b"SISM".to_vec();
    le32(&mut payload, 1);
    le32(&mut payload, sizes.len() as u32);
    for (w, h, index) in sizes {
        le32(&mut payload, *w);
        le32(&mut payload, *h);
        le32(&mut payload, *index);
    }
    csi(&CsiHeader { flags: 0, width: 0, height: 0, scale: 0, pixel_format: &[0; 4], color_space: 0, layout: LAYOUT_MULTISIZED_IMAGE, name }, &t, &payload)
}

pub const ELEMENT_TEXTURE: u16 = 41;
pub const PART_STACK: u16 = 181;
pub const PART_FLATTENED_IMAGE: u16 = 208;
pub const PART_RADIOSITY_IMAGE: u16 = 209;
pub const IDIOM_TV: u16 = 3;
pub const IDIOM_VISION: u16 = 8;

const LAYOUT_IMAGE: u16 = 0;
pub const LAYOUT_LAYER_STACK: u16 = 1002;
pub const LAYOUT_SOLID_LAYER_STACK: u16 = 1018;
const LAYOUT_TEXTURE: u16 = 1007;
const LAYOUT_TEXTURE_IMAGE: u16 = 1008;

fn composition(t: &mut Vec<u8>) {
    let mut c = Vec::new();
    le32(&mut c, 0);
    c.extend_from_slice(&1.0f32.to_le_bytes());
    tlv(t, 0x3ec, &c);
}

/// An image stored as `dmp2` (layout 12): an image set's or an image stack
/// layer's. `payload` is from dmp2::encode.
pub fn dmp2_image_csi(name: &str, width: u32, height: u32, scale: u32, payload: &[u8]) -> Vec<u8> {
    dmp2_image_csi_flags(name, width, height, scale, 16, payload)
}

/// A `dmp2` image with CSI flags given: an image set's rendering intent
/// (16 automatic, 8 template, 0 original).
pub fn dmp2_image_csi_flags(name: &str, width: u32, height: u32, scale: u32, flags: u32, payload: &[u8]) -> Vec<u8> {
    dmp2_pixels_csi(name, width, height, scale, flags, Pixels::Bgra, true, payload, None)
}

/// A `dmp2` image of any pixels, flags as for [`dmp2_image_csi_flags`];
/// a resizable one has its slicing's layout and slices.
#[allow(clippy::too_many_arguments)]
pub fn dmp2_pixels_csi(name: &str, width: u32, height: u32, scale: u32, flags: u32, pixels: Pixels, opaque: bool, payload: &[u8], slicing: Option<&Slicing>) -> Vec<u8> {
    let mut t = Vec::new();
    slices_tlv(&mut t, width, height, slicing);
    let mut metrics = Vec::new();
    for v in [1u32, 0, 0, 0, 0, width, height] {
        le32(&mut metrics, v);
    }
    tlv(&mut t, 0x3eb, &metrics);
    composition(&mut t);
    tlv(&mut t, 0x3ee, &1u32.to_le_bytes());
    tlv(&mut t, 0x3ef, &pixels.row(width, opaque).to_le_bytes());
    let (pixel_format, color_space) = pixels.format();
    let layout = slicing.map_or(LAYOUT_ICON_IMAGE, |s| s.layout);
    csi(&CsiHeader { flags, width, height, scale: scale * 100, pixel_format, color_space, layout, name }, &t, payload)
}

/// A JPEG image (layout 12): no size or colour space in the header, the
/// slice and metrics of a dmp2 image, its Exif orientation, and the JPEG
/// itself as `RAWD`.
pub fn jpeg_csi(name: &str, width: u32, height: u32, scale: u32, flags: u32, orientation: u16, jpeg: &[u8]) -> Vec<u8> {
    let mut t = Vec::new();
    let mut slices = Vec::new();
    for v in [1u32, 0, 0, width, height] {
        le32(&mut slices, v);
    }
    tlv(&mut t, 0x3e9, &slices);
    let mut metrics = Vec::new();
    for v in [1u32, 0, 0, 0, 0, width, height] {
        le32(&mut metrics, v);
    }
    tlv(&mut t, 0x3eb, &metrics);
    composition(&mut t);
    tlv(&mut t, 0x3ee, &u32::from(orientation).to_le_bytes());
    let mut payload = b"DWAR".to_vec();
    le32(&mut payload, 0);
    le32(&mut payload, jpeg.len() as u32);
    payload.extend_from_slice(jpeg);
    csi(&CsiHeader { flags, width: 0, height: 0, scale: scale * 100, pixel_format: b"GEPJ", color_space: 0, layout: LAYOUT_ICON_IMAGE, name }, &t, &payload)
}

/// A data set's file (layout 1000, no size, scale or colour space, pixel
/// format `DATA`): its type identifier and the file as a `RAWD` payload.
pub fn data_csi(uti: &str, data: &[u8]) -> Vec<u8> {
    let mut t = Vec::new();
    composition(&mut t);
    let mut identifier = Vec::new();
    le32(&mut identifier, uti.len() as u32 + 1);
    le32(&mut identifier, 0);
    identifier.extend_from_slice(uti.as_bytes());
    identifier.push(0);
    tlv(&mut t, 0x3ed, &identifier);
    tlv(&mut t, 0x3ee, &1u32.to_le_bytes());
    let mut payload = b"DWAR".to_vec();
    le32(&mut payload, 0);
    le32(&mut payload, data.len() as u32);
    payload.extend_from_slice(data);
    csi(&CsiHeader { flags: 0, width: 0, height: 0, scale: 100, pixel_format: b"ATAD", color_space: 0, layout: LAYOUT_DATA, name: "CoreStructuredImage" }, &t, &payload)
}
const LAYOUT_DATA: u16 = 1000;

/// A colour set's colours (element 85, as image sets').
pub const PART_COLOR: u16 = 217;
const LAYOUT_COLOR: u16 = 1009;

/// A colour (layout 1009, no size or pixel format): `RLOC`, version 1,
/// the colour space's code and the components as doubles.
/// A system colour a colour set refers to is its resolved components with a
/// reference flag after the space's code, then `RLOC`, version 1 and the
/// system colour's name.
pub fn color_csi(name: &str, space: u32, components: &[f64]) -> Vec<u8> {
    color_payload_csi(name, space, components, None)
}

pub fn color_reference_csi(name: &str, space: u32, components: &[f64], reference: &str) -> Vec<u8> {
    color_payload_csi(name, space, components, Some(reference))
}

fn color_payload_csi(name: &str, space: u32, components: &[f64], reference: Option<&str>) -> Vec<u8> {
    let mut t = Vec::new();
    let mut c = Vec::new();
    le32(&mut c, 0);
    c.extend_from_slice(&0.0f32.to_le_bytes());
    tlv(&mut t, 0x3ec, &c);
    tlv(&mut t, 0x3ee, &1u32.to_le_bytes());
    let mut payload = b"RLOC".to_vec();
    le32(&mut payload, 1);
    le32(&mut payload, space | u32::from(reference.is_some()) << 8);
    le32(&mut payload, components.len() as u32);
    for v in components {
        payload.extend_from_slice(&v.to_le_bytes());
    }
    if let Some(reference) = reference {
        payload.extend_from_slice(b"RLOC");
        le32(&mut payload, 1);
        le32(&mut payload, reference.len() as u32);
        payload.extend_from_slice(reference.as_bytes());
    }
    csi(&CsiHeader { flags: 0, width: 0, height: 0, scale: 0, pixel_format: &[0; 4], color_space: 0, layout: LAYOUT_COLOR, name }, &t, &payload)
}

/// An image set's images (part 181, as image stacks').
pub const PART_IMAGE: u16 = 181;
/// A preserved vector image's Vector rendition (keyed by scale).
pub const PART_VECTOR_IMAGE: u16 = 42;

/// An image stack's flattened or radiosity image (layout 0), its payload
/// given.
pub fn stack_image_csi(name: &str, width: u32, height: u32, scale: u32, payload: &[u8]) -> Vec<u8> {
    let mut t = Vec::new();
    let mut slices = Vec::new();
    for v in [1u32, 0, 0, 0, 0] {
        le32(&mut slices, v);
    }
    tlv(&mut t, 0x3e9, &slices);
    composition(&mut t);
    tlv(&mut t, 0x3ee, &1u32.to_le_bytes());
    tlv(&mut t, 0x3ef, &(width * 4).to_le_bytes());
    csi(&CsiHeader { flags: 0, width, height, scale: scale * 100, pixel_format: b"BGRA", color_space: 1, layout: LAYOUT_IMAGE, name }, &t, payload)
}

/// An LZFSE-compressed bitmap payload of rows `stride` bytes apart.
pub fn bitmap_payload(data: &[u8], stride: usize, height: usize, chunked_version: u32) -> Vec<u8> {
    lzfse_bitmap(data, stride, height, MlecVersions { single: 2, chunked: chunked_version })
}

/// A layer of an image stack as its stack rendition lists it.
pub struct StackLayer {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub identifier: u16,
}

/// An image stack (layout 1002 for tvOS, 1018 for visionOS): its layers,
/// back to front, each its position and size in points and its image's
/// rendition key.
pub fn stack_csi(width: u32, height: u32, layout: u16, layers: &[StackLayer]) -> Vec<u8> {
    let n = layers.len() as u32;
    let mut t = Vec::new();
    let mut list = Vec::new();
    le32(&mut list, n);
    le32(&mut list, 0);
    for l in layers {
        for v in [0, l.x, l.y, l.width, l.height, 0] {
            le32(&mut list, v);
        }
        list.extend_from_slice(&1.0f32.to_le_bytes()); // opacity
        le32(&mut list, 16);
        for (a, v) in [(ATTR_ELEMENT, ELEMENT_ICON), (ATTR_PART, PART_STACK), (ATTR_IDENTIFIER, l.identifier)] {
            le16(&mut list, a);
            le16(&mut list, v);
        }
        le32(&mut list, 0);
    }
    tlv(&mut t, 0x3f4, &list);
    // Per-layer properties, at their defaults.
    for (kind, layer) in [(0x3fc, &[0u8, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0][..]), (0x3fd, &[0u8; 20][..]), (0x3fe, &[0u8; 12][..])] {
        let mut v = Vec::new();
        le32(&mut v, n);
        le32(&mut v, 0);
        for _ in layers {
            v.extend_from_slice(layer);
        }
        tlv(&mut t, kind, &v);
    }
    composition(&mut t);
    let uti = b"public.layeredimage\0";
    let mut u = Vec::new();
    le32(&mut u, uti.len() as u32);
    le32(&mut u, 0);
    u.extend_from_slice(uti);
    tlv(&mut t, 0x3ed, &u);
    tlv(&mut t, 0x3ee, &1u32.to_le_bytes());
    let payload = [b"DWAR".as_slice(), &[0u8; 8]].concat();
    csi(&CsiHeader { flags: 0, width, height, scale: 100, pixel_format: b"ATAD", color_space: 0, layout, name: "Contents.json" }, &t, &payload)
}

/// Metal's pixel formats of visionOS's layer textures.
pub const TEXTURE_R32_FLOAT: u32 = 55;
pub const TEXTURE_RG8_SNORM: u32 = 32;

/// A visionOS layer texture's descriptor (layout 1007): its Metal pixel
/// format and its image's rendition key, (attribute, value) in the order
/// given.
pub fn texture_csi(name: &str, width: u32, height: u32, format: u32, key: &[(u16, u16)]) -> Vec<u8> {
    let mut t = Vec::new();
    composition(&mut t);
    tlv(&mut t, 0x3ee, &1u32.to_le_bytes());
    let mut v = Vec::new();
    for x in [0u32, 0, 1] {
        le32(&mut v, x);
    }
    tlv(&mut t, 0x3f6, &v);
    let mut p = b"RTXT".to_vec();
    for x in [0, format, 1, 1] {
        le32(&mut p, x);
    }
    le16(&mut p, 1);
    le16(&mut p, 1);
    le32(&mut p, 4 * key.len() as u32 + 4);
    le32(&mut p, 0);
    for (a, x) in key {
        le16(&mut p, *a);
        le16(&mut p, *x);
    }
    le32(&mut p, 0);
    csi(&CsiHeader { flags: 0, width, height, scale: 0, pixel_format: b"BGRA", color_space: 1, layout: LAYOUT_TEXTURE, name }, &t, &p)
}

/// A visionOS layer texture's data (layout 1008), rows `row_bytes` apart.
pub fn texture_image_csi(name: &str, width: u32, height: u32, scale: u32, row_bytes: u32, data: &[u8]) -> Vec<u8> {
    let mut t = Vec::new();
    composition(&mut t);
    tlv(&mut t, 0x3ee, &1u32.to_le_bytes());
    tlv(&mut t, 0x3ef, &row_bytes.to_le_bytes());
    let payload = lzfse_bitmap(data, row_bytes as usize, height as usize, MlecVersions { single: 2, chunked: 1 });
    csi(&CsiHeader { flags: 0, width, height, scale: scale * 100, pixel_format: b"BGRA", color_space: 0, layout: LAYOUT_TEXTURE_IMAGE, name }, &t, &payload)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An Xcode not known here takes the nearest known one's versions:
    /// 27.0's before 27.2, 27.3's from it on.
    #[test]
    fn nearest_library_versions_by_xcode() {
        assert_eq!(nearest_library_versions("27.2").coreui, 1011);
        assert_eq!(nearest_library_versions("27.0").coreui, 1010);
        assert_eq!(nearest_library_versions("26.6").coreui, 1010);
        assert_eq!(nearest_library_versions("27.1").coreui, 1010);
        assert_eq!(nearest_library_versions("27.2").coreui_project, "1011.4");
        assert_eq!(nearest_library_versions("27.2.1").coreui_project, "1011.4");
        assert_eq!(nearest_library_versions("27.3").coreui_project, "1011.5");
        assert_eq!(nearest_library_versions("28.0").coreui_project, "1011.5");
        assert!(library_versions("26.6").is_none());
    }

    /// A name whose identifier is 0 is refused, whatever it names.
    #[test]
    fn identifier_of_zero() {
        for name in ["s21012", "s32519"] {
            assert_eq!(crate::hashed_identifier(name), 0);
            for part in [PART_IMAGE, PART_COLOR, PART_ICON_IMAGE] {
                let of = |id: u16| {
                    let facets = vec![Facet { name: name.into(), attrs: vec![(ATTR_PART, part), (ATTR_IDENTIFIER, id)] }];
                    Catalog { key_format: vec![ATTR_PART, ATTR_IDENTIFIER], facets, appearances: Vec::new(), schema_version: 2, key_semantics: 2, renditions: Vec::new(), xcode: "Xcode 27.2 (27B52)".into(), deployment_target: "26.0".into(), platform: "ios".into() }.to_bytes()
                };
                assert!(of(0).unwrap_err().contains("identifier 0"));
                assert!(of(7).is_ok());
            }
        }
    }

    /// What Xcode 27.3's catalogs record, on every platform.
    #[test]
    fn xcode_27_3_versions() {
        let v = library_versions("27.3").unwrap();
        assert_eq!(v.main_version(), "@(#)PROGRAM:CoreUI  PROJECT:CoreUI-1011.5 [LAR]");
        for platform in ["ios", "macosx", "atv", "watch", "vision"] {
            assert_eq!(
                v.authoring_tool(platform),
                "@(#)PROGRAM:CoreThemeDefinition  PROJECT:CoreThemeDefinition-664 [LAR] [IIO-2851.2.5][LAR] AppleJPEG[1][32]  CMPhoto[1][225]] [IR-120(hw)]"
            );
        }
    }
}

/// A sprite atlas's list of its image sets' names (layout 1005, element 9,
/// part 127): a count, a zero, then each name's length and bytes.
pub fn atlas_contents_csi(names: &[&str]) -> Vec<u8> {
    let mut t = Vec::new();
    tlv(&mut t, 0x3ec, &[0u8; 8]);
    tlv(&mut t, 0x3ee, &1u32.to_le_bytes());
    let mut list = Vec::new();
    le32(&mut list, names.len() as u32);
    le32(&mut list, 0);
    for n in names {
        le32(&mut list, n.len() as u32);
        list.extend_from_slice(n.as_bytes());
    }
    tlv(&mut t, 0x3f5, &list);
    csi(&CsiHeader { flags: 0, width: 0, height: 0, scale: 100, pixel_format: &[0; 4], color_space: 0, layout: 1005, name: "CoreStructuredImage" }, &t, &[])
}

/// A sprite atlas's packed atlas at a scale (layout 1004, ARGB): its
/// images as layers, by identifier, in the four lists an icon stack has
/// (0x3f4, 0x3fc to 0x3fe), with empty rectangles and full opacity.
pub fn explicit_packed_csi(name: &str, width: u32, height: u32, scale: u32, members: &[Vec<(u16, u16)>], payload: &[u8]) -> Vec<u8> {
    let n = members.len() as u32;
    let list = |each: &dyn Fn(&[(u16, u16)], &mut Vec<u8>)| {
        let mut v = Vec::new();
        le32(&mut v, n);
        le32(&mut v, 0);
        for m in members {
            each(m, &mut v);
        }
        v
    };
    let mut t = Vec::new();
    let mut slices = Vec::new();
    for v in [1u32, 0, 0, 0, 0] {
        le32(&mut slices, v);
    }
    tlv(&mut t, 0x3e9, &slices);
    tlv(
        &mut t,
        0x3f4,
        &list(&|m, v| {
            for x in [0u32; 6] {
                le32(v, x);
            }
            v.extend_from_slice(&1.0f32.to_le_bytes());
            let mut key = m.to_vec();
            key.sort_by_key(|a| a.0);
            le32(v, 4 * key.len() as u32 + 4);
            for (a, x) in key {
                le16(v, a);
                le16(v, x);
            }
            le32(v, 0);
        }),
    );
    tlv(
        &mut t,
        0x3fc,
        &list(&|_, v| {
            le32(v, 0);
            v.extend_from_slice(&0f32.to_le_bytes());
            le32(v, 1);
            v.push(0);
        }),
    );
    tlv(&mut t, 0x3fd, &list(&|_, v| v.extend_from_slice(&[0; 20])));
    tlv(&mut t, 0x3fe, &list(&|_, v| v.extend_from_slice(&[0; 12])));
    composition(&mut t);
    tlv(&mut t, 0x3ee, &1u32.to_le_bytes());
    tlv(&mut t, 0x3ef, &Pixels::Bgra.row(width, false).to_le_bytes());
    let (pixel_format, color_space) = Pixels::Bgra.format();
    csi(&CsiHeader { flags: 0, width, height, scale: scale * 100, pixel_format, color_space, layout: LAYOUT_PACKED_IMAGE, name }, &t, payload)
}

/// An image in a sprite atlas (layout 1003): its whole image's size first
/// (0x3e9), then as a link is, at its trimmed size; when trimmed, where
/// (0x3f3: the whole image's size, then the rectangle kept from the top
/// left).
#[allow(clippy::too_many_arguments)]
pub fn explicit_link_csi(name: &str, rect: (u32, u32, u32, u32), whole: (u32, u32), trimmed: Option<(u32, u32)>, scale: u32, flags: u32, pixels: Pixels, atlas: &[(u16, u16)]) -> Vec<u8> {
    let (x, y, w, h) = rect;
    let mut t = Vec::new();
    slices_tlv(&mut t, whole.0, whole.1, None);
    let mut metrics = Vec::new();
    for v in [1u32, 0, 0, 0, 0, w, h] {
        le32(&mut metrics, v);
    }
    tlv(&mut t, 0x3eb, &metrics);
    let mut link = b"KLNI".to_vec();
    for v in [0u32, x, y, w, h] {
        le32(&mut link, v);
    }
    le16(&mut link, LAYOUT_ICON_IMAGE);
    let mut key: Vec<(u16, u16)> = atlas.to_vec();
    key.sort_by_key(|a| a.0);
    le32(&mut link, 4 * key.len() as u32 + 4);
    for (a, v) in key {
        le16(&mut link, a);
        le16(&mut link, v);
    }
    le32(&mut link, 0);
    tlv(&mut t, 0x3f2, &link);
    composition(&mut t);
    tlv(&mut t, 0x3ee, &1u32.to_le_bytes());
    if let Some((tx, ty)) = trimmed {
        let mut trim = Vec::new();
        for v in [0x3f3u32, 0, whole.0, whole.1, tx, ty, w, h] {
            le32(&mut trim, v);
        }
        tlv(&mut t, 0x3f3, &trim);
    }
    let (pixel_format, color_space) = pixels.format();
    csi(&CsiHeader { flags, width: w, height: h, scale: scale * 100, pixel_format, color_space, layout: LAYOUT_INTERNAL_LINK, name }, &t, &[])
}
