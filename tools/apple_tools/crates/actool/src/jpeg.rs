//! The metadata of an image set's JPEG as Xcode stores it. Xcode keeps the
//! picture (tables, frames, scans and what follows) byte for byte, and has
//! ImageIO write the metadata before it again. Each rule is from Xcode's
//! outputs for JPEGs of our own (docs/clean-room/actool.md, "JPEG images");
//! what they don't settle is refused.

use std::collections::BTreeMap;

const XMP_HEADER: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
const PHOTOSHOP: &[u8] = b"Photoshop 3.0\0";

fn unsupported(what: &str) -> String {
    format!("a JPEG with {what} is not supported by this actool: how Xcode writes it is not established")
}

/// The JPEG Xcode stores for an image set's JPEG, its size and orientation.
pub fn stored(j: &[u8]) -> Result<(Vec<u8>, u32, u32, u16), String> {
    if !j.starts_with(&[0xff, 0xd8]) {
        return Err("not a JPEG".into());
    }
    // The metadata, by marker, up to the first table or frame.
    let mut kept: Vec<(u8, Vec<u8>)> = Vec::new();
    let (mut exif, mut xmp, mut photoshop) = (None, None, None);
    let mut picture = None;
    let mut size = None;
    let mut i = 2;
    loop {
        let head = j.get(i..i + 4).filter(|h| h[0] == 0xff).ok_or("a JPEG this actool can't read")?;
        let (marker, len) = (head[1], u16::from_be_bytes([head[2], head[3]]) as usize);
        let body = j.get(i + 4..(i + 2 + len).max(i + 4)).filter(|_| len >= 2).ok_or("a truncated JPEG")?;
        let metadata = (0xe0..=0xef).contains(&marker) || marker == 0xfe;
        if metadata && picture.is_some() {
            // From the first table on, everything is kept as it is; but an
            // Exif there is read as well, and written before too.
            if [0xe1, 0xed].contains(&marker) {
                return Err(unsupported("Exif, XMP or Photoshop metadata after its tables"));
            }
        } else if metadata {
            let once = |slot: &mut Option<Vec<u8>>, v: &[u8], what: &str| match slot.replace(v.to_vec()) {
                Some(_) => Err(unsupported(&format!("two segments of {what}"))),
                None => Ok(()),
            };
            match marker {
                0xe1 if body.starts_with(b"Exif\0\0") => once(&mut exif, &body[6..], "Exif")?,
                0xe1 if body.starts_with(XMP_HEADER) && body.get(XMP_HEADER.len()) == Some(&b'<') => once(&mut xmp, &body[XMP_HEADER.len()..], "XMP")?,
                // Its version may be another, and something may stand before it.
                0xe1 if body.starts_with(b"http://ns.adobe.com/xap/") => return Err(unsupported("XMP after another header")),
                0xe1 if body.starts_with(b"http://ns.adobe.com/xmp/extension/") => return Err(unsupported("extended XMP")),
                0xed if body.starts_with(PHOTOSHOP) => once(&mut photoshop, &body[PHOTOSHOP.len()..], "Photoshop resources")?,
                // Beside another's, Photoshop's are written differently.
                0xed => return Err(unsupported("an APP13 segment other than Photoshop's")),
                // One of this length becomes another.
                0xe0 if body.len() == 16 => return Err(unsupported("an APP0 segment of 16 bytes")),
                // Kept as they are: JFIF and its extension, Adobe's, and
                // every APP2 with a name, which ends with a NUL: colour
                // profiles, the index of further pictures and others.
                0xe0 | 0xea | 0xee => kept.push((marker, segment(marker, body)?)),
                0xe2 if body.iter().take(30).any(|&c| c == 0) => kept.push((marker, segment(marker, body)?)),
                0xe2 if body.len() > 30 && body.contains(&0) => return Err(unsupported("an APP2 segment of so long a name")),
                // Dropped: comments and every other application's.
                _ => {}
            }
        } else {
            picture.get_or_insert(i);
            match marker {
                0xda => break,
                0xc0..=0xc2 => {
                    let b = body.get(..5).ok_or("a truncated JPEG")?;
                    size = Some((u16::from_be_bytes([b[3], b[4]]) as u32, u16::from_be_bytes([b[1], b[2]]) as u32));
                }
                0xc4 | 0xdb | 0xdd => {}
                m => return Err(unsupported(&format!("marker {m:#04x}"))),
            }
        }
        i += 2 + len;
    }
    let (w, h) = size.ok_or("a JPEG without a frame")?;
    let (exif, resources, orientation) = merge(exif.as_deref(), xmp.as_deref(), photoshop.as_deref())?;
    if let Some(tiff) = exif {
        kept.push((0xe1, segment(0xe1, &[b"Exif\0\0", tiff.as_slice()].concat())?));
    }
    if let Some(r) = resources {
        kept.push((0xed, segment(0xed, &[PHOTOSHOP, r.as_slice()].concat())?));
    }
    // By marker, and the file's order within one.
    kept.sort_by_key(|k| k.0);
    let mut out = j[..2].to_vec();
    kept.into_iter().for_each(|k| out.extend(k.1));
    out.extend_from_slice(&j[picture.unwrap_or(i)..]);
    Ok((out, w, h, orientation))
}

fn segment(marker: u8, body: &[u8]) -> Result<Vec<u8>, String> {
    let len = u16::try_from(body.len() + 2).map_err(|_| unsupported("metadata that outgrows its segment"))?;
    Ok([&[0xff, marker], &len.to_be_bytes()[..], body].concat())
}

/// An entry's type, count and value, big-endian.
type Value = (u16, u32, Vec<u8>);
type Ifd = BTreeMap<u16, Value>;

#[derive(Default)]
struct Exif {
    main: Ifd,
    exif: Ifd,
    thumbnail: Option<Vec<u8>>,
    /// The main IFD has a compression, which is dropped but counts as an
    /// entry for [`DEPENDENT`].
    compression: bool,
    /// Texts without any that keep others for the entry out.
    blocked: Vec<u16>,
    /// Texts dropped because they aren't in UTF-8 or go on after a date.
    broken: Vec<u16>,
    /// The main IFD's orientation when it is one of the eight, else the
    /// thumbnail's.
    orientation: Option<u16>,
}

/// The main IFD's description, software, date and artist are written only
/// beside another entry than these and the copyright.
const DEPENDENT: [u16; 4] = [0x10e, 0x131, 0x132, 0x13b];
const COPYRIGHT: u16 = 0x8298;

/// The Exif, Photoshop resources and orientation written for a file's.
#[allow(clippy::type_complexity)]
fn merge(exif: Option<&[u8]>, xmp: Option<&[u8]>, photoshop: Option<&[u8]>) -> Result<(Option<Vec<u8>>, Option<Vec<u8>>, u16), String> {
    let mut e = exif.map_or_else(|| Ok(Exif::default()), read_exif)?;
    let mut x = xmp.map_or_else(|| Ok(Xmp::default()), read_xmp)?;
    let p = photoshop.map(read_photoshop).transpose()?;
    if e.blocked.iter().any(|t| main_kind(*t).is_some()) && p.is_some() {
        return Err(unsupported("an empty description, artist or copyright in its Exif, beside Photoshop resources"));
    }
    let of_xmp = |t: &u16| {
        x.main.contains_key(t) || x.exif.contains_key(t) || x.modified.is_some() && [0x132, 0x9290].contains(t) || x.texts.iter().any(|f| f.0.tag() == *t) || x.dates.iter().any(|d| d.0.tag() == *t || [0x9291, 0x9292].contains(t))
    };
    if !e.broken.is_empty() && (p.is_some() || e.broken.iter().any(of_xmp)) {
        return Err(unsupported("a damaged text in its Exif that its XMP or Photoshop resources may replace"));
    }
    if x.touches && p.is_some() {
        return Err(unsupported("an XMP rating or IPTC property without a dataset, beside Photoshop resources"));
    }
    // A digest that isn't the record's: the record was changed after the
    // XMP, whose properties for it count for nothing.
    if p.as_ref().is_some_and(|p| p.stale) {
        // Its own win over the Exif's as well, so they must say the same.
        let of_record = |id: u8| p.iter().flat_map(|p| &p.datasets).filter(|d| d.0 == id).map(|d| d.1.as_slice()).collect::<Vec<_>>();
        for f in [Field::Copyright, Field::Description, Field::Artist, Field::Original, Field::Digitized] {
            let (one, other) = f.datasets();
            let given = [of_record(one), of_record(other)];
            let of_exif = e.main.get(&f.tag()).or(e.exif.get(&f.tag())).map(|v| &v.2[..v.2.len() - 1]);
            let same = match (given.each_ref().map(Vec::as_slice), of_exif) {
                ([[], []], _) => true,
                ([[d], [t]], Some(v)) if t.len() >= 6 => v.iter().filter(|c| c.is_ascii_digit()).eq(d.iter().chain(&t[..6])),
                ([[text], []], Some(v)) if !matches!(f, Field::Original | Field::Digitized) => *text == v,
                _ => false,
            };
            if !same && of_exif.is_some() {
                return Err(unsupported("an IPTC record with another record's digest, beside an Exif entry for the same"));
            }
            // XMP's own that the Exif has too is taken out of the Exif.
            if given.iter().all(Vec::is_empty) && of_exif.is_some_and(|v| x.dates.iter().any(|d| d.0 == f && d.1.exif().as_bytes() == v)) {
                return Err(unsupported("an IPTC record with another record's digest, beside a date its Exif and XMP share"));
            }
            if !same && x.texts.is_empty() && x.dates.is_empty() {
                return Err(unsupported("a date, copyright, caption or byline in an IPTC record with another record's digest"));
            }
        }
        x.texts.clear();
        x.dates.clear();
    }
    let of_record = |id: u8| p.as_ref().and_then(|p| p.datasets.iter().find(|d| d.0 == id)).map(|d| d.1.as_slice());
    // A date of the Exif's that is the record's too gives way to XMP's.
    for (f, _) in &x.dates {
        let (date, time) = f.datasets();
        let of_exif = e.exif.get(&f.tag()).map(|v| v.2.iter().copied().filter(u8::is_ascii_digit).collect::<Vec<_>>());
        if let (Some(v), Some(d), Some(t)) = (of_exif, of_record(date), of_record(time)) {
            if v.starts_with(d) && d.len() == 8 && t.get(..6) == Some(&v[8..]) {
                e.exif.remove(&f.tag());
            }
        }
    }
    let own: Vec<u16> = e.main.keys().chain(e.exif.keys()).copied().collect();

    // The Exif's own entries come first, then XMP's, then the record's. A
    // date's fraction comes with it, if the Exif has none.
    let mut second = std::mem::take(&mut x.exif);
    second.retain(|t, _| !e.blocked.contains(t));
    let fraction = |second: &mut Ifd, tag: u16, d: &Date| {
        if let Some(f) = &d.fraction {
            second.insert(tag, ascii_value(f));
        }
    };
    if let Some(d) = &x.modified {
        let v = ascii_value(&d.exif());
        if e.main.get(&0x132).is_none_or(|own| *own == v) {
            x.main.insert(0x132, v);
            fraction(&mut second, 0x9290, d);
        }
    }
    for (f, d) in &x.dates {
        let v = ascii_value(&d.exif());
        // The fraction comes with the same date as well.
        if e.exif.get(&f.tag()).is_some_and(|own| *own != v) {
            continue;
        }
        second.insert(f.tag(), v);
        fraction(&mut second, if *f == Field::Original { 0x9291 } else { 0x9292 }, d);
    }
    let mut main = std::mem::take(&mut x.main);
    main.append(&mut e.main);
    second.append(&mut e.exif);
    for f in [Field::Original, Field::Digitized] {
        let (date, time) = f.datasets();
        if second.contains_key(&f.tag()) {
            continue;
        }
        match (of_record(date), of_record(time)) {
            (Some(d), Some(t)) if d.len() == 8 && t.len() >= 6 && d.iter().chain(&t[..6]).all(u8::is_ascii_digit) => {
                let (d, t) = (String::from_utf8_lossy(d), String::from_utf8_lossy(t));
                second.insert(f.tag(), ascii_value(&format!("{}:{}:{} {}:{}:{}", &d[..4], &d[4..6], &d[6..8], &t[..2], &t[2..4], &t[4..6])));
            }
            (None, None) => {}
            _ => return Err(unsupported("a date in its IPTC record this actool can't read")),
        }
    }
    for f in [Field::Copyright, Field::Description, Field::Artist] {
        if e.blocked.contains(&f.tag()) {
            continue;
        }
        let of_xmp = x.texts.iter().find(|t| t.0 == f).map(|t| t.1.join("; "));
        let of_record: Vec<_> = p.iter().flat_map(|p| &p.datasets).filter(|d| d.0 == f.datasets().0).map(|d| String::from_utf8_lossy(&d.1)).collect();
        let value = of_xmp.or(Some(of_record.join("; ")).filter(|v| !v.is_empty()));
        if let (Some(v), false) = (value, main.contains_key(&f.tag())) {
            main.insert(f.tag(), ascii_value(&v));
        }
    }
    // The record gets them all the same.
    let all = main.clone();
    let anchored = e.compression || x.counts || main.keys().any(|t| *t != COPYRIGHT && !DEPENDENT.contains(t));
    if !anchored {
        main.retain(|t, _| !DEPENDENT.contains(t));
    }

    let resources = p.map(|p| p.written(&own, &all, &second, &x)).transpose()?.flatten();
    let orientation = e.orientation.unwrap_or(1);
    if main.is_empty() && second.is_empty() {
        return Ok((None, resources, orientation));
    }
    if e.thumbnail.is_some() && main.is_empty() {
        return Err(unsupported("a thumbnail and no entry in its Exif's main IFD"));
    }
    Ok((Some(write_exif(&main, &second, e.thumbnail.as_deref())), resources, orientation))
}

fn ascii_value(v: &str) -> Value {
    let b = [v.as_bytes(), b"\0"].concat();
    (2, b.len() as u32, b)
}

// Exif.

/// How an entry ImageIO keeps is written.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// Text up to its first NUL, and one; without any, dropped.
    Text,
    /// A text of this many bytes with its NUL; others are dropped.
    Name(u32),
    /// A text of seven bytes with its NUL, blanks too; others are dropped.
    Offset,
    /// A text of a date's form; others are dropped.
    Date,
    /// This many SHORTs.
    Short(u32),
    Long,
    /// A LONG, which may be read from a SHORT.
    Size,
    Rational,
    Signed,
    /// This many bytes, as they are.
    Bytes(u32),
    Orientation,
    Flash,
    Comment,
    /// Kept in a form not established.
    Unknown,
}

fn main_kind(tag: u16) -> Option<Kind> {
    Some(match tag {
        0x106 | 0x128 => Kind::Short(1),
        0x112 => Kind::Orientation,
        0x10d | 0x10e | 0x10f | 0x110 | 0x131 | 0x13b | 0x13c | COPYRIGHT => Kind::Text,
        0x132 => Kind::Date,
        0x11a | 0x11b | 0x11e | 0x11f => Kind::Rational,
        0x142 | 0x143 => Kind::Long,
        0x12d | 0x13e | 0x13f => Kind::Unknown,
        // The Exif IFD's entries here weren't tried, but for this one.
        0x8830 => return None,
        t if exif_kind(t).is_some() => Kind::Unknown,
        _ => return None,
    })
}

fn exif_kind(tag: u16) -> Option<Kind> {
    Some(match tag {
        0x829a | 0x829d | 0x9102 | 0x9202 | 0x9205 | 0x9206 | 0x920a | 0xa20b | 0xa20e | 0xa20f | 0xa215 | 0xa404 | 0xa500 => Kind::Rational,
        0x9201 | 0x9203 | 0x9204 => Kind::Signed,
        0x8822 | 0x8827 | 0x8830 | 0x9207 | 0x9208 | 0xa001 | 0xa210 | 0xa217 | 0xa401..=0xa403 | 0xa405..=0xa40a | 0xa40c | 0xa460 => Kind::Short(1),
        0x9209 => Kind::Flash,
        0x9214 => Kind::Short(4),
        0xa461 => Kind::Short(2),
        0x8831..=0x8835 => Kind::Long,
        0xa002 | 0xa003 => Kind::Size,
        0x9000 | 0x9101 | 0xa000 => Kind::Bytes(4),
        0xa300 | 0xa301 => Kind::Bytes(1),
        0x9003 | 0x9004 => Kind::Date,
        0x8824 | 0x9290..=0x9292 | 0xa430 | 0xa431 | 0xa433..=0xa435 => Kind::Text,
        0x9010..=0x9012 => Kind::Offset,
        0xa004 => Kind::Name(13),
        0xa420 => Kind::Name(33),
        0x9286 => Kind::Comment,
        0xa214 | 0xa432 => Kind::Unknown,
        _ => return None,
    })
}

/// A TIFF's bytes and byte order. Every offset is checked.
struct Tiff<'a> {
    b: &'a [u8],
    big: bool,
}

type Raw<'a> = (u16, u16, u32, &'a [u8]);

impl<'a> Tiff<'a> {
    fn short(&self, b: &[u8]) -> u16 {
        let a = [b[0], b[1]];
        if self.big { u16::from_be_bytes(a) } else { u16::from_le_bytes(a) }
    }

    fn long(&self, b: &[u8]) -> u32 {
        let a = [b[0], b[1], b[2], b[3]];
        if self.big { u32::from_be_bytes(a) } else { u32::from_le_bytes(a) }
    }

    fn slice(&self, at: usize, len: usize) -> Result<&'a [u8], String> {
        at.checked_add(len).and_then(|end| self.b.get(at..end)).ok_or_else(|| "a JPEG with Exif that points outside itself is not supported by this actool".to_string())
    }

    /// The entries of the IFD at `at`, and the next IFD's place. An entry of
    /// an unknown type has no value; one tag twice is refused.
    fn ifd(&self, at: usize) -> Result<(Vec<Raw<'a>>, usize), String> {
        let n = self.short(self.slice(at, 2)?) as usize;
        // ImageIO skips an IFD of 255 entries or more.
        if n > 254 {
            return Err(unsupported("more than 254 entries in an Exif IFD"));
        }
        let table = self.slice(at + 2, 12 * n + 4)?;
        let mut out: Vec<Raw> = Vec::with_capacity(n);
        for e in table.chunks_exact(12).take(n) {
            let (tag, typ, count) = (self.short(e), self.short(&e[2..]), self.long(&e[4..]));
            let unit = match typ {
                1 | 2 | 6 | 7 | 129 => 1,
                3 | 8 => 2,
                4 | 9 | 11 | 13 => 4,
                5 | 10 | 12 => 8,
                _ => return Err(unsupported("an Exif entry of an unknown type")),
            };
            let len = (count as usize).checked_mul(unit).ok_or_else(|| unsupported("an Exif entry this long"))?;
            let value = if len <= 4 { self.slice(self.offset(e) + 8, len)? } else { self.slice(self.long(&e[8..]) as usize, len)? };
            if out.iter().any(|o| o.0 == tag) {
                return Err(unsupported("an Exif entry given twice"));
            }
            out.push((tag, typ, count, value));
        }
        Ok((out, self.long(&table[12 * n..]) as usize))
    }

    fn offset(&self, part: &[u8]) -> usize {
        part.as_ptr() as usize - self.b.as_ptr() as usize
    }

    /// An entry's value as it is written; none when it is dropped.
    fn value(&self, kind: Kind, (tag, typ, count, v): Raw) -> Result<Option<Value>, String> {
        let wrong = || unsupported(&format!("Exif entry {tag:#06x} of this type, count or value"));
        let shorts = |n: u32| -> Value { (3, n, v.chunks_exact(2).flat_map(|b| self.short(b).to_be_bytes()).collect()) };
        Ok(match kind {
            Kind::Name(n) if typ == 2 && count != n => None,
            Kind::Offset if typ == 2 && count != 7 => None,
            Kind::Text | Kind::Date | Kind::Name(_) | Kind::Offset if typ == 2 => {
                let end = v.iter().position(|&b| b == 0).unwrap_or(v.len());
                // A copyright may hold the photographer's and the editor's.
                if tag == COPYRIGHT && v[end..].iter().any(|&b| b != 0) {
                    return Err(wrong());
                }
                // Of what follows the first NUL, ImageIO tells whether it is
                // a text, but not strictly, and not in three of the main
                // IFD's, where a copyright sign may be a single byte.
                let three = [0x10e, 0x13b, COPYRIGHT].contains(&tag);
                match std::str::from_utf8(&v[..end]) {
                    Err(_) if three && v[..end].contains(&0xa9) => return Err(wrong()),
                    Ok("") | Err(_) => None,
                    Ok(_) if !three && std::str::from_utf8(v).is_err() => return Err(wrong()),
                    Ok(t) if t.starts_with('\u{feff}') => return Err(wrong()),
                    Ok(t) if kind == Kind::Date && count != 20 && is_date(t)? => {
                        if tag == 0x132 || count < 20 {
                            return Err(wrong());
                        }
                        None
                    }
                    // Blanks are nothing, but in three of the main IFD's.
                    Ok(t) if !matches!(kind, Kind::Date | Kind::Offset) && ![0x10e, 0x13b, COPYRIGHT].contains(&tag) && t.trim_matches(' ').is_empty() => None,
                    Ok(t) if kind == Kind::Date && !is_date(t)? => None,
                    Ok(t) => Some(ascii_value(t)),
                }
            }
            Kind::Short(n) if (typ, count) == (3, n) => Some(shorts(n)),
            Kind::Flash if (typ, count) == (3, 1) && self.short(v) <= 127 => Some(shorts(1)),
            Kind::Orientation if (typ, count) == (3, 1) => {
                let o = self.short(v);
                Some((3, 1, if (1..=8).contains(&o) { o } else { 1 }.to_be_bytes().to_vec()))
            }
            Kind::Long | Kind::Size if (typ, count) == (4, 1) => Some((4, 1, self.long(v).to_be_bytes().to_vec())),
            Kind::Size if (typ, count) == (3, 1) => Some((4, 1, u32::from(self.short(v)).to_be_bytes().to_vec())),
            Kind::Rational | Kind::Signed if (typ, count) == (if kind == Kind::Signed { 10 } else { 5 }, 1) => {
                let (a, b) = (self.long(v), self.long(&v[4..]));
                let written = match kind {
                    _ if b == 0 && a != 0 => Some([0, 0, 0, 0, 0, 0, 0, 1].to_vec()),
                    Kind::Signed => rational((a as i32).into(), (b as i32).into(), i32::MAX as u32),
                    _ => rational(a.into(), b.into(), u32::MAX),
                };
                Some((typ, 1, written.ok_or_else(wrong)?))
            }
            Kind::Bytes(n) if (typ, count) == (7, n) => match tag {
                0x9000 if !v.iter().all(u8::is_ascii_digit) => return Err(wrong()),
                0x9101 if v != [1, 2, 3, 0] => return Err(wrong()),
                0xa000 if v != b"0100" => return Err(wrong()),
                _ => Some((7, n, v.to_vec())),
            },
            // Its first eight bytes name the character code: text in ASCII is
            // kept, and none, or one without a code, dropped.
            Kind::Comment if typ == 7 => match v.strip_prefix(b"ASCII\0\0\0") {
                Some(t) if t.is_ascii() && t.first().is_some_and(|&c| c != 0) => Some((7, count, v.to_vec())),
                Some([]) => None,
                None if v.iter().all(|&b| b == 0) || v.starts_with(&[0; 8]) => None,
                _ => return Err(wrong()),
            },
            _ => return Err(wrong()),
        })
    }
}

/// Whether an entry is a text that is dropped for what it holds.
fn is_broken((_, typ, _, v): Raw) -> bool {
    typ == 2 && (std::str::from_utf8(v).is_err() || v.len() > 20 && v[19] == 0 && v[..19].contains(&b':'))
}

/// Whether a text is a date as Exif has it (`2026:12:28 13:14:15`, its
/// numbers whatever they are); refused when it is none of the forms tried.
fn is_date(t: &str) -> Result<bool, String> {
    let form: String = t.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect();
    match form.as_str() {
        "0000:00:00 00:00:00" => Ok(true),
        "    :  :     :  :  " | "0000-00-00 00:00:00" | "0000:00:00" => Ok(false),
        _ => Err(unsupported("a date in its Exif this actool can't read")),
    }
}

/// A fraction as ImageIO writes it back: that of its value, the first of its
/// continued fraction's convergents within 1e-9 of it, relatively, whose
/// remainders are exact and quotients rounded (26,314 of 26,314 tried, signed
/// and not). None for a zero denominator, and for a value past `max`.
fn rational(num: i64, den: i64, max: u32) -> Option<Vec<u8>> {
    if den == 0 {
        return None;
    }
    let (value, max) = (num as f64 / den as f64, f64::from(max));
    let x = value.abs();
    if x > max {
        return None;
    }
    let (mut h, mut h1, mut k, mut k1) = (1f64, 0f64, 0f64, 1f64);
    let (mut r0, mut r1) = (x, 1f64);
    while r1 > 0.0 {
        let q = (r0 / r1).floor();
        let (nh, nk) = (q * h + h1, q * k + k1);
        if nh > max || nk > max {
            break;
        }
        (h, h1, k, k1) = (nh, h, nk, k);
        if (h / k - x).abs() <= 1e-9 * x {
            break;
        }
        (r0, r1) = (r1, r0 % r1);
    }
    let n = if value < 0.0 { -(h as i64) as u32 } else { h as u32 };
    Some([n.to_be_bytes(), (k as u32).to_be_bytes()].concat())
}

fn read_exif(b: &[u8]) -> Result<Exif, String> {
    let big = match b.get(..4) {
        Some(b"MM\0\x2a") => true,
        Some(b"II\x2a\0") => false,
        _ => return Err(unsupported("Exif this actool can't read")),
    };
    let t = Tiff { b, big };
    let mut out = Exif::default();
    let (entries, next) = t.ifd(t.long(t.slice(4, 4)?) as usize)?;
    let mut second = None;
    for e in entries {
        match (e.0, e.1, e.2) {
            (0x8769, 4, 1) => second = Some(t.long(e.3) as usize),
            // GPS is dropped; but one of its time and date alone, or beside
            // one that isn't, is kept with other entries.
            (0x8825, 4, 1) => {
                let gps = t.ifd(t.long(e.3) as usize)?.0;
                let one = |tag| gps.iter().find(|g| g.0 == tag);
                let both = match (one(7), one(0x1d)) {
                    (None, None) => true,
                    // A time far out of range counts as none; these were kept.
                    (Some(&(_, 5, 3, v)), Some(&(_, 2, 11, d))) if v.chunks_exact(8).zip([25, 61, 61]).all(|(v, most)| u64::from(t.long(v)) <= most * u64::from(t.long(&v[4..]).max(1))) => d.iter().zip(b"0000:00:00\0").all(|(a, b)| if *b == b'0' { a.is_ascii_digit() } else { a == b }),
                    _ => false,
                };
                if gps.len() > 1 && !both {
                    return Err(unsupported("a GPS time without a date, or a date without a time"));
                }
            }
            (0x8769 | 0x8825, ..) => return Err(unsupported("an Exif IFD's place this actool can't read")),
            (0x103, ..) => out.compression = true,
            _ => {
                if [0x10e, 0x13b, COPYRIGHT].contains(&e.0) && e.1 == 2 && e.3.first() == Some(&0) {
                    out.blocked.push(e.0);
                }
                let value = main_kind(e.0).map(|k| t.value(k, e)).transpose()?.flatten();
                if value.is_none() && main_kind(e.0).is_some() && is_broken(e) {
                    out.broken.push(e.0);
                }
                if let Some(v) = value {
                    if e.0 == 0x112 {
                        out.orientation = Some(t.short(e.3)).filter(|o| (1..=8).contains(o));
                    }
                    out.main.insert(e.0, v);
                }
            }
        }
    }
    // The maker's note, the interoperability IFD and entries ImageIO doesn't
    // know (every number was tried) are dropped.
    if let Some(at) = second {
        for e in t.ifd(at)?.0 {
            match (e.0, e.1, e.2) {
                (0xa005, 4, 1) => drop(t.ifd(t.long(e.3) as usize)?),
                (0xa005, ..) => return Err(unsupported("an Exif IFD's place this actool can't read")),
                (0x112, ..) => return Err(unsupported("an orientation in the Exif IFD")),
                _ => {}
            }
            if exif_kind(e.0) == Some(Kind::Offset) && (e.1, e.2) == (2, 7) && e.3[0] == 0 {
                out.blocked.push(e.0);
            }
            let value = exif_kind(e.0).map(|k| t.value(k, e)).transpose()?.flatten();
            if value.is_none() && exif_kind(e.0).is_some() && is_broken(e) {
                out.broken.push(e.0);
            }
            if let Some(v) = value {
                out.exif.insert(e.0, v);
            }
        }
    }
    // The thumbnail's IFD. Its picture is kept; its entries are the main
    // IFD's, but its orientation is the image's when the main has none.
    if next != 0 {
        let (entries, after) = t.ifd(next)?;
        if after != 0 {
            return Err(unsupported("a third IFD in its Exif"));
        }
        let one = |tag| entries.iter().find(|e| e.0 == tag);
        if let (None, Some(e)) = (out.orientation, one(0x112)) {
            let o = Some(e).filter(|e| (e.1, e.2) == (3, 1)).map(|e| t.short(e.3)).filter(|o| (1..=8).contains(o));
            if o.is_none() && !out.main.contains_key(&0x112) {
                return Err(unsupported("a thumbnail's orientation other than 1 to 8"));
            }
            out.orientation = o;
        }
        if let (Some(&(_, 4, 1, at)), Some(&(_, 4, 1, len))) = (one(0x201), one(0x202)) {
            let picture = t.slice(t.long(at) as usize, t.long(len) as usize)?;
            if !(picture.starts_with(&[0xff, 0xd8, 0xff]) && picture.windows(2).any(|w| w == [0xff, 0xd9])) {
                return Err(unsupported("a thumbnail that isn't a whole JPEG"));
            }
            out.thumbnail = Some(picture.to_vec());
        } else if one(0x201).is_some() || one(0x202).is_some() || one(0x111).is_some() {
            return Err(unsupported("a thumbnail this actool can't read"));
        }
    }
    Ok(out)
}

/// The TIFF of an Exif: big-endian, the main IFD at 8, its values after it,
/// the Exif IFD the same way, then the thumbnail's and the thumbnail.
fn write_exif(main: &Ifd, exif: &Ifd, thumbnail: Option<&[u8]>) -> Vec<u8> {
    let len = |ifd: &Ifd| 2 + 12 * ifd.len() + 4 + ifd.values().filter(|v| v.2.len() > 4).map(|v| v.2.len().div_ceil(2) * 2).sum::<usize>();
    let long = |v: usize| -> Value { (4, 1, (v as u32).to_be_bytes().to_vec()) };
    let mut main = main.clone();
    if !exif.is_empty() {
        main.insert(0x8769, long(0));
    }
    let exif_at = 8 + len(&main);
    let third_at = exif_at + if exif.is_empty() { 0 } else { len(exif) };
    if !exif.is_empty() {
        main.insert(0x8769, long(exif_at));
    }
    let mut out = b"MM\0\x2a\0\0\0\x08".to_vec();
    write_ifd(&mut out, &main, if thumbnail.is_some() { third_at } else { 0 });
    if !exif.is_empty() {
        write_ifd(&mut out, exif, 0);
    }
    if let Some(t) = thumbnail {
        let mut third: Ifd = [0x112, 0x11a, 0x11b, 0x128].iter().filter_map(|k| Some((*k, main.get(k)?.clone()))).collect();
        third.insert(0x103, (3, 1, vec![0, 6]));
        third.insert(0x202, long(t.len()));
        third.insert(0x201, long(0));
        third.insert(0x201, long(third_at + len(&third)));
        write_ifd(&mut out, &third, 0);
        out.extend_from_slice(t);
    }
    out
}

fn write_ifd(out: &mut Vec<u8>, ifd: &Ifd, next: usize) {
    let mut at = out.len() + 2 + 12 * ifd.len() + 4;
    let mut data = Vec::new();
    out.extend_from_slice(&(ifd.len() as u16).to_be_bytes());
    for (tag, (typ, count, v)) in ifd {
        out.extend_from_slice(&tag.to_be_bytes());
        out.extend_from_slice(&typ.to_be_bytes());
        out.extend_from_slice(&count.to_be_bytes());
        let mut padded = v.clone();
        padded.resize(v.len().div_ceil(2) * 2, 0);
        if v.len() <= 4 {
            padded.resize(4, 0);
            out.extend_from_slice(&padded);
        } else {
            out.extend_from_slice(&(at as u32).to_be_bytes());
            at += padded.len();
            data.extend(padded);
        }
    }
    out.extend_from_slice(&(next as u32).to_be_bytes());
    out.extend(data);
}

// XMP.

/// What an XMP property and an IPTC dataset both say.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Field {
    Copyright,
    Description,
    Artist,
    /// `DateTimeOriginal`.
    Original,
    /// `DateTimeDigitized`.
    Digitized,
    /// Another dataset, which Exif has no entry for.
    Dataset(u8),
}

impl Field {
    /// Its datasets of the record's second part: the date's and the time's
    /// for a date.
    fn datasets(&self) -> (u8, u8) {
        match self {
            Field::Copyright => (116, 0),
            Field::Description => (120, 0),
            Field::Artist => (80, 0),
            Field::Original => (55, 60),
            Field::Digitized => (62, 63),
            Field::Dataset(n) => (*n, 0),
        }
    }

    /// Its Exif entry.
    fn tag(&self) -> u16 {
        match self {
            Field::Copyright => COPYRIGHT,
            Field::Description => 0x10e,
            Field::Artist => 0x13b,
            Field::Original => 0x9003,
            Field::Digitized => 0x9004,
            Field::Dataset(_) => 0,
        }
    }
}

/// A date as XMP writes it.
#[derive(Debug, PartialEq)]
struct Date {
    /// `20261228`, `131415` and `+0100`.
    date: String,
    time: Option<String>,
    zone: String,
    fraction: Option<String>,
}

impl Date {
    /// `2026-12-28`, with a time or not, whose fraction and zone may lack, and
    /// with a zone its seconds. The numbers may be any; ImageIO ignores other
    /// forms, or reads them otherwise.
    fn read(t: &str) -> Option<Date> {
        let digits = |s: &str, form: &str| {
            let same = s.len() == form.len() && s.bytes().zip(form.bytes()).all(|(a, b)| if b == b'0' { a.is_ascii_digit() } else { a == b });
            same.then(|| s.bytes().filter(u8::is_ascii_digit).map(char::from).collect::<String>())
        };
        let (date, rest) = t.split_once('T').map_or((t, None), |(d, r)| (d, Some(r)));
        let date = digits(date, "0000-00-00")?;
        let Some(rest) = rest else {
            return Some(Date { date, time: None, zone: String::new(), fraction: None });
        };
        let (rest, zone) = match rest.find(['Z', '+', '-']) {
            Some(at) if &rest[at..] == "Z" => (&rest[..at], "+0000".to_string()),
            Some(at) => (&rest[..at], format!("{}{}", &rest[at..at + 1], digits(&rest[at + 1..], "00:00")?)),
            None => (rest, String::new()),
        };
        let (rest, fraction) = match rest.split_once('.') {
            Some((r, "0")) => (r, None),
            Some((r, f)) if (1..=6).contains(&f.len()) && f.bytes().all(|b| b.is_ascii_digit()) && f.bytes().any(|b| b != b'0') => (r, Some(f.to_string())),
            Some(_) => return None,
            None => (rest, None),
        };
        let time = match digits(rest, "00:00:00") {
            Some(t) => t,
            None if fraction.is_none() && !zone.is_empty() => digits(rest, "00:00")? + "00",
            None => return None,
        };
        Some(Date { date, time: Some(time), zone, fraction })
    }

    /// As Exif has it, without the zone.
    fn exif(&self) -> String {
        let (d, t) = (&self.date, self.time.as_deref().unwrap_or("000000"));
        format!("{}:{}:{} {}:{}:{}", &d[..4], &d[4..6], &d[6..], &t[..2], &t[2..4], &t[4..])
    }
}

#[derive(Default)]
struct Xmp {
    /// The main and the Exif IFD's entries that nothing in an IPTC record
    /// says, but the main IFD's date.
    main: Ifd,
    exif: Ifd,
    modified: Option<Date>,
    /// The others.
    texts: Vec<(Field, Vec<String>)>,
    dates: Vec<(Field, Date)>,
    /// A property ImageIO takes for IPTC's but has no dataset for.
    touches: bool,
    /// A property of the main IFD's that is dropped, but counts as an entry
    /// for [`DEPENDENT`].
    counts: bool,
}

/// A property's value.
#[derive(Debug, PartialEq)]
enum Property {
    Plain(String),
    List(Vec<String>),
    Structure,
}

/// The namespaces of the properties tried, by their usual prefixes.
const NAMESPACES: &[(&str, &str)] = &[
    ("xmp", "http://ns.adobe.com/xap/1.0/"),
    ("xmpMM", "http://ns.adobe.com/xap/1.0/mm/"),
    ("dc", "http://purl.org/dc/elements/1.1/"),
    ("xmpRights", "http://ns.adobe.com/xap/1.0/rights/"),
    ("xmpBJ", "http://ns.adobe.com/xap/1.0/bj/"),
    ("xmpTPg", "http://ns.adobe.com/xap/1.0/t/pg/"),
    ("pdf", "http://ns.adobe.com/pdf/1.3/"),
    ("photoshop", "http://ns.adobe.com/photoshop/1.0/"),
    ("crs", "http://ns.adobe.com/camera-raw-settings/1.0/"),
    ("tiff", "http://ns.adobe.com/tiff/1.0/"),
    ("exif", "http://ns.adobe.com/exif/1.0/"),
    ("exifEX", "http://cipa.jp/exif/1.0/"),
    ("aux", "http://ns.adobe.com/exif/1.0/aux/"),
    ("lr", "http://ns.adobe.com/lightroom/1.0/"),
    ("Iptc4xmpCore", "http://iptc.org/std/Iptc4xmpCore/1.0/xmlns/"),
    ("Iptc4xmpExt", "http://iptc.org/std/Iptc4xmpExt/2008-02-29/"),
    ("plus", "http://ns.useplus.org/ldf/xmp/1.0/"),
    ("GettyImagesGIFT", "http://xmp.gettyimages.com/gift/1.0/"),
    ("MicrosoftPhoto", "http://ns.microsoft.com/photo/1.0/"),
    ("illustrator", "http://ns.adobe.com/illustrator/1.0/"),
    ("GPano", "http://ns.google.com/photos/1.0/panorama/"),
    ("hdrgm", "http://ns.adobe.com/hdr-gain-map/1.0/"),
    ("xmpDM", "http://ns.adobe.com/xmp/1.0/DynamicMedia/"),
    ("digiKam", "http://www.digikam.org/ns/1.0/"),
    ("mwgrs", "http://www.metadataworkinggroup.com/schemas/regions/"),
    ("GCamera", "http://ns.google.com/photos/1.0/camera/"),
];

/// Properties that go to an Exif entry of their own, whose [`Kind`] says how.
const ENTRIES: &[(&str, u16)] = &[
    ("tiff:PhotometricInterpretation", 0x106),
    ("tiff:DocumentName", 0x10d),
    ("tiff:Make", 0x10f),
    ("tiff:Model", 0x110),
    ("tiff:Orientation", 0x112),
    ("tiff:XResolution", 0x11a),
    ("tiff:YResolution", 0x11b),
    ("tiff:XPosition", 0x11e),
    ("tiff:YPosition", 0x11f),
    ("tiff:ResolutionUnit", 0x128),
    ("tiff:HostComputer", 0x13c),
    ("tiff:TileWidth", 0x142),
    ("tiff:TileLength", 0x143),
    ("exif:ExposureTime", 0x829a),
    ("exif:FNumber", 0x829d),
    ("exif:ExposureProgram", 0x8822),
    ("exif:SpectralSensitivity", 0x8824),
    ("exif:ISOSpeedRatings", 0x8827),
    ("exif:ExifVersion", 0x9000),
    ("exif:OffsetTime", 0x9010),
    ("exif:OffsetTimeOriginal", 0x9011),
    ("exif:OffsetTimeDigitized", 0x9012),
    ("exif:CompressedBitsPerPixel", 0x9102),
    ("exif:ShutterSpeedValue", 0x9201),
    ("exif:ApertureValue", 0x9202),
    ("exif:BrightnessValue", 0x9203),
    ("exif:ExposureBiasValue", 0x9204),
    ("exif:MaxApertureValue", 0x9205),
    ("exif:SubjectDistance", 0x9206),
    ("exif:MeteringMode", 0x9207),
    ("exif:LightSource", 0x9208),
    ("exif:FocalLength", 0x920a),
    ("exif:ColorSpace", 0xa001),
    ("exif:PixelXDimension", 0xa002),
    ("exif:PixelYDimension", 0xa003),
    ("exif:RelatedSoundFile", 0xa004),
    ("exif:FlashEnergy", 0xa20b),
    ("exif:FocalPlaneXResolution", 0xa20e),
    ("exif:FocalPlaneYResolution", 0xa20f),
    ("exif:FocalPlaneResolutionUnit", 0xa210),
    ("exif:ExposureIndex", 0xa215),
    ("exif:SensingMethod", 0xa217),
    ("exif:CustomRendered", 0xa401),
    ("exif:ExposureMode", 0xa402),
    ("exif:WhiteBalance", 0xa403),
    ("exif:DigitalZoomRatio", 0xa404),
    ("exif:SceneCaptureType", 0xa406),
    ("exif:GainControl", 0xa407),
    ("exif:Contrast", 0xa408),
    ("exif:Saturation", 0xa409),
    ("exif:Sharpness", 0xa40a),
    ("exif:ImageUniqueID", 0xa420),
    ("exifEX:PhotographicSensitivity", 0x8827),
    ("exifEX:SensitivityType", 0x8830),
    ("exifEX:StandardOutputSensitivity", 0x8831),
    ("exifEX:RecommendedExposureIndex", 0x8832),
    ("exifEX:ISOSpeed", 0x8833),
    ("exifEX:ISOSpeedLatitudeyyy", 0x8834),
    ("exifEX:ISOSpeedLatitudezzz", 0x8835),
    ("exifEX:CameraOwnerName", 0xa430),
    ("exifEX:BodySerialNumber", 0xa431),
    ("exifEX:LensMake", 0xa433),
    ("exifEX:LensModel", 0xa434),
    ("exifEX:LensSerialNumber", 0xa435),
    ("exifEX:Gamma", 0xa500),
];

/// Properties that are texts of an IPTC record too. Of two for one, the
/// first here is used.
const TEXTS: &[(&str, Field)] = &[
    ("dc:creator", Field::Artist),
    ("tiff:Artist", Field::Artist),
    ("dc:rights", Field::Copyright),
    ("tiff:Copyright", Field::Copyright),
    ("dc:description", Field::Description),
    ("tiff:ImageDescription", Field::Description),
    ("Iptc4xmpCore:IntellectualGenre", Field::Dataset(4)),
    ("dc:title", Field::Dataset(5)),
    ("photoshop:Urgency", Field::Dataset(10)),
    ("Iptc4xmpCore:SubjectCode", Field::Dataset(12)),
    ("photoshop:Category", Field::Dataset(15)),
    ("photoshop:SupplementalCategories", Field::Dataset(20)),
    ("dc:subject", Field::Dataset(25)),
    ("photoshop:Instructions", Field::Dataset(40)),
    ("photoshop:AuthorsPosition", Field::Dataset(85)),
    ("photoshop:City", Field::Dataset(90)),
    ("Iptc4xmpCore:Location", Field::Dataset(92)),
    ("photoshop:State", Field::Dataset(95)),
    ("Iptc4xmpCore:CountryCode", Field::Dataset(100)),
    ("photoshop:Country", Field::Dataset(101)),
    ("photoshop:TransmissionReference", Field::Dataset(103)),
    ("photoshop:Headline", Field::Dataset(105)),
    ("photoshop:Credit", Field::Dataset(110)),
    ("photoshop:Source", Field::Dataset(115)),
    ("photoshop:CaptionWriter", Field::Dataset(122)),
];

/// Properties without an effect, but that ImageIO keeps Photoshop's resources
/// where it would drop or empty them.
const TOUCHING: &[(&str, &str)] = &[
    ("xmp", "Rating"),
    // Beside most other properties only.
    ("xmpRights", "UsageTerms"),
    ("Iptc4xmpCore", "CreatorContactInfo Scene"),
    (
        "Iptc4xmpExt",
        "AddlModelInfo ArtworkOrObject DigImageGUID DigitalSourceType Event Genre LocationCreated LocationShown MaxAvailHeight MaxAvailWidth ModelAge OrganisationInImageCode OrganisationInImageName PersonInImage PersonInImageWDetails ProductInImage RegistryId",
    ),
];

/// Properties without an effect: each tried as a number, a text, a fraction,
/// a date, three kinds of list and a structure, beside an Exif and Photoshop
/// resources.
const DROPPED: &[(&str, &str)] = &[
    ("xmp", "Advisory BaseURL Format Identifier Label MetadataDate Nickname PageInfo Thumbnails"),
    ("xmpMM", "DerivedFrom DocumentID History Ingredients InstanceID LastURL ManageTo ManageUI ManagedFrom Manager ManagerVariant OriginalDocumentID Pantry RenditionClass RenditionOf RenditionParams SaveID SubjectOf VersionID Versions"),
    ("dc", "contributor coverage date format identifier language publisher relation source type"),
    ("xmpRights", "Certificate Marked Owner WebStatement"),
    ("xmpBJ", "JobRef"),
    ("xmpTPg", "Colorants Fonts HasVisibleOverprint HasVisibleTransparency MaxPageSize NPages PlateNames"),
    ("pdf", "Keywords PDFVersion Producer Trapped"),
    ("photoshop", "CameraProfiles ColorMode DocumentAncestors EmbeddedXMPDigest History ICCProfile LayersInfo LegacyIPTCDigest SidecarForExtension TextLayers"),
    ("crs", "AlreadyApplied AutoBrightness AutoContrast AutoExposure AutoLateral AutoLateralCA AutoShadows Blacks2012 BlueHue BlueSaturation Brightness CameraProfile CameraProfileDigest ChromaticAberrationB ChromaticAberrationR Clarity Clarity2012 ColorNoiseReduction Contrast Contrast2012 ConvertToGrayscale CropAngle CropBottom CropHeight CropLeft CropRight CropTop CropUnits CropWidth DefringeGreenAmount DefringePurpleAmount Dehaze Exposure Exposure2012 GrainAmount GreenHue GreenSaturation HasCrop HasSettings Highlights2012 HueAdjustmentAqua HueAdjustmentBlue HueAdjustmentGreen HueAdjustmentMagenta HueAdjustmentOrange HueAdjustmentPurple HueAdjustmentRed HueAdjustmentYellow LensManualDistortionAmount LensProfileEnable Look LuminanceAdjustmentRed LuminanceSmoothing OverrideLookVignette ParametricDarks ParametricHighlightSplit ParametricHighlights ParametricLights ParametricMidtoneSplit ParametricShadowSplit ParametricShadows PerspectiveAspect PerspectiveHorizontal PerspectiveRotate PerspectiveScale PerspectiveUpright PerspectiveVertical PostCropVignetteAmount ProcessVersion RawFileName RedHue RedSaturation Saturation SaturationAdjustmentRed ShadowTint Shadows Shadows2012 SharpenDetail SharpenEdgeMasking SharpenRadius Sharpness SplitToningBalance SplitToningHighlightHue SplitToningHighlightSaturation SplitToningShadowHue SplitToningShadowSaturation Temperature Texture Tint ToneCurve ToneCurveName ToneCurvePV2012 ToneMapStrength UprightVersion Version Vibrance VignetteAmount VignetteMidpoint WhiteBalance Whites2012"),
    ("tiff", "BitsPerSample Compression ImageLength ImageWidth NativeDigest PlanarConfiguration PrimaryChromaticities ReferenceBlackWhite SamplesPerPixel WhitePoint YCbCrCoefficients YCbCrPositioning YCbCrSubSampling"),
    ("exif", "CFAPattern FlashpixVersion FocalLengthIn35mmFilm GPSAltitude GPSAltitudeRef GPSAreaInformation GPSDOP GPSDateStamp GPSDestBearing GPSDestBearingRef GPSDestDistance GPSDestDistanceRef GPSDestLatitude GPSDestLongitude GPSDifferential GPSHPositioningError GPSImgDirection GPSImgDirectionRef GPSLatitude GPSLongitude GPSMapDatum GPSMeasureMode GPSProcessingMethod GPSSatellites GPSSpeed GPSSpeedRef GPSStatus GPSTimeStamp GPSTrack GPSTrackRef GPSVersionID NativeDigest OECF SpatialFrequencyResponse SubSecTime SubSecTimeDigitized SubSecTimeOriginal SubjectDistanceRange SubjectLocation"),
    ("exifEX", "CompositeImage Humidity ImageEditor ImageTitle InteroperabilityIndex LensSpecification OffsetTime Photographer Pressure Temperature"),
    ("aux", "ApproximateFocusDistance DistortionCorrectionAlreadyApplied EnhanceDetailsAlreadyApplied Firmware FlashCompensation ImageNumber IsMergedHDR IsMergedPanorama LateralChromaticAberrationCorrectionAlreadyApplied Lens LensID LensInfo LensSerialNumber NeutralDensityFactor OwnerName SerialNumber VignetteCorrectionAlreadyApplied"),
    ("lr", "hierarchicalSubject privateRTKInfo weightedFlatSubject"),
    ("Iptc4xmpCore", "AltTextAccessibility ExtDescrAccessibility"),
    ("Iptc4xmpExt", "CVterm DigitalSourcefileType EventId ImageRegion IptcLastEdited"),
    ("plus", "CopyrightOwner DataMining ImageCreator ImageSupplier ImageSupplierImageID Licensor MinorModelAgeDisclosure ModelReleaseStatus PropertyReleaseStatus Version"),
    ("GettyImagesGIFT", "AssetID CallForImage CameraFilename CameraMakeModel Composition DLref ExclusiveCoverage OriginalFilename Personality PhotographersContactInformation"),
    ("MicrosoftPhoto", "CameraSerialNumber DateAcquired FlashManufacturer FlashModel LastKeywordXMP LensManufacturer LensModel Rating"),
    ("illustrator", "CreatorSubTool StartupProfile Type"),
    ("xmpDM", "absPeakAudioFilePath album artist audioSampleRate cameraModel comment director duration genre good instrument key logComment releaseDate scene shotDate shotLocation shotName startTimecode tempo videoFrameSize"),
    ("GPano", "CaptureSoftware CroppedAreaImageWidthPixels FullPanoWidthPixels PoseHeadingDegrees ProjectionType StitchingSoftware UsePanoramaViewer"),
    ("hdrgm", "BaseRenditionIsHDR GainMapMax GainMapMin Gamma HDRCapacityMax HDRCapacityMin OffsetHDR OffsetSDR Version"),
    ("digiKam", "ColorLabel PickLabel TagsList"),
    ("mwgrs", "Regions"),
    ("GCamera", "BurstID MicroVideo MotionPhoto SpecialTypeID"),
];

/// Whether an XML text has elements more than 100 deep: the parser calls
/// itself for each, and a segment holds enough of them to use up its stack.
/// Only as exact as the parser needs, which stops at what isn't well-formed.
fn is_deep(mut t: &str) -> bool {
    let mut depth = 0usize;
    while let Some(at) = t.find('<') {
        t = &t[at..];
        // What may hold tags that aren't any.
        let other = [("<!--", "-->"), ("<![CDATA[", "]]>"), ("<?", "?>")].into_iter().find(|o| t.starts_with(o.0));
        let len = if let Some((start, end)) = other {
            t[start.len()..].find(end).map(|e| start.len() + e + end.len())
        } else {
            let mut quote = None;
            t.bytes().position(|b| {
                match quote {
                    Some(q) if q == b => quote = None,
                    None if b == b'"' || b == b'\'' => quote = Some(b),
                    _ => {}
                }
                quote.is_none() && b == b'>'
            })
        };
        let Some(len) = len else { return false };
        if other.is_none() {
            if t.starts_with("</") {
                depth = depth.saturating_sub(1);
            } else if t.as_bytes()[len - 1] != b'/' {
                depth += 1;
            }
            if depth > 100 {
                return true;
            }
        }
        t = &t[len..];
    }
    false
}

/// An XMP packet's properties, by where ImageIO writes them.
fn read_xmp(packet: &[u8]) -> Result<Xmp, String> {
    const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
    let cannot = || unsupported("XMP this actool can't read");
    let text = std::str::from_utf8(packet).map_err(|_| cannot())?;
    let at = text.find("<x:xmpmeta").ok_or_else(cannot)?;
    let end = text.find("</x:xmpmeta>").ok_or_else(cannot)? + 12;
    // Before it only instructions, comments and blanks; what is after it
    // doesn't matter.
    let mut before = &text[..at];
    loop {
        before = before.trim_start_matches([' ', '\t', '\r', '\n', '\0']);
        let after = [("<?", "?>"), ("<!--", "-->")].iter().find_map(|(start, end)| before.strip_prefix(start)?.split_once(end));
        match after {
            Some((_, rest)) => before = rest,
            None if before.is_empty() => break,
            None => return Err(cannot()),
        }
    }
    let text = text.get(at..end).ok_or_else(cannot)?;
    if is_deep(text) {
        return Err(unsupported("XMP nested this deep"));
    }
    let doc = roxmltree::Document::parse(text).map_err(|_| cannot())?;
    let mut seen: Vec<(String, Property)> = Vec::new();
    for d in doc.root_element().children().flat_map(|r| r.children()).filter(|d| d.is_element()) {
        if (d.tag_name().namespace(), d.tag_name().name()) != (Some(RDF), "Description") {
            return Err(cannot());
        }
        let mut add = |ns: Option<&str>, name: &str, value: Property| {
            let prefix = NAMESPACES.iter().find(|n| Some(n.1) == ns).ok_or_else(|| unsupported(&format!("XMP property {name}")))?.0;
            let name = format!("{prefix}:{name}");
            if seen.iter().any(|s| s.0 == name) {
                return Err(unsupported(&format!("XMP property {name} twice")));
            }
            seen.push((name, value));
            Ok(())
        };
        for a in d.attributes().filter(|a| a.namespace() != Some(RDF)) {
            add(a.namespace(), a.name(), Property::Plain(a.value().to_string()))?;
        }
        for c in d.children().filter(|c| c.is_element()) {
            let rdf = |n: &roxmltree::Node, names: &[&str]| n.tag_name().namespace() == Some(RDF) && names.contains(&n.tag_name().name());
            let plain = |n: &roxmltree::Node| n.children().all(|t| t.is_text()) && n.attributes().all(|a| a.name() == "lang");
            let inside: Vec<_> = c.children().filter(|c| c.is_element()).collect();
            let value = match inside.as_slice() {
                [] if plain(&c) => Property::Plain(c.text().unwrap_or("").to_string()),
                [list] if rdf(list, &["Alt", "Bag", "Seq"]) && list.children().filter(|l| l.is_element()).all(|l| rdf(&l, &["li"]) && plain(&l)) => {
                    Property::List(list.children().filter(|l| l.is_element()).map(|l| l.text().unwrap_or("").to_string()).collect())
                }
                _ => Property::Structure,
            };
            add(c.tag_name().namespace(), c.tag_name().name(), value)?;
        }
    }

    let mut out = Xmp::default();
    let take = |seen: &mut Vec<(String, Property)>, name: &str| seen.iter().position(|s| s.0 == name).map(|k| seen.remove(k).1);
    let text = |v: &str| Some(v.to_string()).filter(|t| !t.is_empty() && t.trim() == t && !t.contains(char::is_control));
    let one = |v: &Property| match v {
        Property::Plain(t) => text(t),
        Property::List(l) if l.len() == 1 => text(&l[0]),
        _ => None,
    };
    let bad = |name: &str| unsupported(&format!("XMP property {name} of this value"));
    // Of two for one entry the first is used.
    for (name, tag) in [("xmp:CreatorTool", 0x131), ("tiff:Software", 0x131)] {
        if let Some(v) = take(&mut seen, name) {
            let v = one(&v).ok_or_else(|| bad(name))?;
            out.main.entry(tag).or_insert_with(|| ascii_value(&v));
        }
    }
    for (name, field) in [
        ("xmp:ModifyDate", None),
        ("tiff:DateTime", None),
        ("xmp:CreateDate", Some(Field::Digitized)),
        ("exif:DateTimeDigitized", Some(Field::Digitized)),
        ("photoshop:DateCreated", Some(Field::Original)),
        ("exif:DateTimeOriginal", Some(Field::Original)),
    ] {
        if let Some(v) = take(&mut seen, name) {
            let date = Some(&v).and_then(|v| if let Property::Plain(t) = v { Date::read(t) } else { None }).ok_or_else(|| bad(name))?;
            match field {
                None => drop(out.modified.get_or_insert(date)),
                Some(f) if !out.dates.iter().any(|d| d.0 == f) => out.dates.push((f, date)),
                _ => {}
            }
        }
    }
    for (name, field) in TEXTS {
        if let Some(v) = take(&mut seen, name) {
            let values = match &v {
                Property::List(l) if !l.is_empty() && *name != "tiff:ImageDescription" => l.iter().map(|t| text(t)).collect::<Option<Vec<_>>>(),
                Property::Plain(t) => text(t).map(|t| vec![t]),
                _ => None,
            };
            // Several are taken where a list is meant.
            let values = values.filter(|v| v.len() == 1 || ["dc:creator", "dc:subject", "photoshop:SupplementalCategories"].contains(name));
            let values = values.ok_or_else(|| bad(name))?;
            if !out.texts.iter().any(|t| t.0 == *field) {
                out.texts.push((*field, values));
            }
        }
    }
    for (name, tag) in ENTRIES {
        if let Some(v) = take(&mut seen, name) {
            let main = name.starts_with("tiff:");
            let kind = if main { main_kind(*tag) } else { exif_kind(*tag) };
            // A number is read from a list only for the sensitivity.
            let list = !matches!(v, Property::Plain(_)) && *tag != 0x8827;
            let value = one(&v).and_then(|t| match kind? {
                Kind::Text | Kind::Name(_) | Kind::Offset => Some(ascii_value(&t)),
                _ if list => None,
                Kind::Short(1) => Some((3, 1, t.parse::<u16>().ok()?.to_be_bytes().to_vec())),
                Kind::Orientation => Some((3, 1, t.parse::<u16>().ok().filter(|o| (1..=8).contains(o))?.to_be_bytes().to_vec())),
                Kind::Long | Kind::Size => Some((4, 1, t.parse::<u32>().ok()?.to_be_bytes().to_vec())),
                Kind::Rational => t.split_once('/').and_then(|(a, b)| Some((5, 1, rational(a.parse::<u32>().ok()?.into(), b.parse::<u32>().ok()?.into(), i32::MAX as u32)?))),
                Kind::Signed => t.split_once('/').and_then(|(a, b)| Some((10, 1, rational(a.parse::<i32>().ok()?.into(), b.parse::<i32>().ok()?.into(), i32::MAX as u32)?))),
                Kind::Bytes(4) => Some((7, 4, t.as_bytes().to_vec())).filter(|v| v.2.len() == 4 && v.2.iter().all(u8::is_ascii_digit)),
                _ => None,
            });
            let value = value.ok_or_else(|| bad(name))?;
            if if main { &mut out.main } else { &mut out.exif }.insert(*tag, value).is_some() {
                return Err(unsupported("two XMP properties for one Exif entry"));
            }
        }
    }
    for (name, value) in &seen {
        let among = |l: &[(&str, &str)]| name.split_once(':').is_some_and(|(p, n)| l.iter().any(|d| d.0 == p && d.1.split(' ').any(|x| x == n)));
        // Lists of numbers that are written.
        if ["tiff:WhitePoint", "tiff:PrimaryChromaticities", "exif:SubjectLocation"].contains(&name.as_str()) && !matches!(value, Property::Plain(_)) {
            return Err(bad(name));
        }
        if among(TOUCHING) {
            out.touches = true;
        } else if !among(DROPPED) {
            return Err(unsupported(&format!("XMP property {name}")));
        } else if name.starts_with("tiff:") {
            out.counts = true;
        }
    }
    Ok(out)
}

// Photoshop's resources.

/// The datasets of an IPTC record's second part that ImageIO writes back
/// (all 255 tried).
const KEPT_DATASETS: [u8; 39] = [
    4, 5, 7, 10, 12, 15, 20, 22, 25, 26, 27, 40, 42, 45, 47, 50, 55, 60, 62, 63, 65, 70, 80, 85, 90, 92, 95, 100, 101, 103, 105, 110, 115, 116, 120, 122, 130, 131, 135,
];

struct Photoshop<'a> {
    /// Id, name with its length and padding, and data.
    resources: Vec<(u16, &'a [u8], &'a [u8])>,
    /// The record's datasets but for its character set and version.
    datasets: Vec<(u8, Vec<u8>)>,
    /// There is no record, or nothing in it, or it ends the resources and
    /// has eight bytes at most, which ImageIO reads but doesn't replace.
    apart: bool,
    stale: bool,
}

fn read_photoshop(mut b: &[u8]) -> Result<Photoshop<'_>, String> {
    let cannot = || unsupported("Photoshop resources this actool can't read");
    let mut resources: Vec<(u16, &[u8], &[u8])> = Vec::new();
    let mut apart = true;
    while !b.is_empty() {
        let head = b.get(..7).filter(|h| h.starts_with(b"8BIM")).ok_or_else(cannot)?;
        let name = (1 + head[6] as usize).div_ceil(2) * 2;
        let l = b.get(6 + name..10 + name).ok_or_else(cannot)?;
        let len = u32::from_be_bytes([l[0], l[1], l[2], l[3]]) as usize;
        let at = 10 + name;
        let data = at.checked_add(len).and_then(|end| b.get(at..end)).ok_or_else(cannot)?;
        let id = u16::from_be_bytes([b[4], b[5]]);
        if id == 0x404 {
            apart = len == 0 || b.len() - at <= 8;
        }
        resources.push((id, &b[6..6 + name], data));
        if len % 2 == 1 && b.get(at + len).is_some_and(|&p| p != 0) {
            return Err(unsupported("a Photoshop resource whose padding isn't zero"));
        }
        // Without the last one's padding, and with bytes after it, what is
        // written is cut short or longer.
        b = b.get(at + len + len % 2..).filter(|b| b.len() != 1).ok_or_else(|| unsupported("Photoshop resources of an odd length"))?;
    }
    let find = |id: u16| {
        let mut all = resources.iter().filter(|r| r.0 == id);
        match (all.next(), all.next()) {
            (_, Some(_)) => Err(unsupported("two IPTC records or digests")),
            (r, None) => Ok(r.map(|r| r.2)),
        }
    };
    let (record, digest) = (find(0x404)?, find(0x425)?);
    if digest.is_some_and(|d| d.len() != 16) {
        return Err(cannot());
    }
    let mut datasets = Vec::new();
    let r = record.unwrap_or(&[]);
    let mut k = 0;
    while k < r.len() {
        let d = r.get(k..k + 5).filter(|d| d[0] == 0x1c && d[3] & 0x80 == 0).ok_or_else(|| unsupported("an IPTC record this actool can't read"))?;
        let len = u16::from_be_bytes([d[3], d[4]]) as usize;
        let value = r.get(k + 5..k + 5 + len).ok_or_else(|| unsupported("an IPTC record this actool can't read"))?;
        k += 5 + len;
        match (d[1], d[2]) {
            (1, 90) | (2, 0) => {}
            (2, id) if KEPT_DATASETS.contains(&id) && value.is_ascii() && !value.is_empty() && !value.contains(&0) => datasets.push((id, value.to_vec())),
            _ => return Err(unsupported("IPTC datasets ImageIO leaves out, or values other than ASCII or with a NUL")),
        }
    }
    let stale = !r.is_empty() && digest.is_some_and(|d| d != crate::md5::digest(r));
    Ok(Photoshop { apart, resources, datasets, stale })
}

impl Photoshop<'_> {
    /// The resources as ImageIO writes them: the record's datasets with
    /// XMP's and Exif's, and its digest theirs. One that is apart is kept,
    /// and one with theirs added at the end, as it is without one; without
    /// either the resources are dropped.
    fn written(&self, own: &[u16], main: &Ifd, exif: &Ifd, xmp: &Xmp) -> Result<Option<Vec<u8>>, String> {
        // Some are several datasets, as artists are.
        let several = |v: &[u8]| v.windows(2).any(|w| w == b"; ");
        if self.datasets.iter().any(|d| [4, 85, 122].contains(&d.0) && several(&d.1))
            || xmp.texts.iter().any(|t| matches!(t.0, Field::Dataset(4 | 12 | 20 | 85 | 122)) && t.1.iter().any(|v| several(v.as_bytes())))
        {
            return Err(unsupported("an IPTC text or XMP property with a semicolon that Xcode splits"));
        }
        let mut sets: Vec<(u8, Vec<Vec<u8>>)> = Vec::new();
        for (id, v) in &self.datasets {
            match sets.iter_mut().find(|s| s.0 == *id) {
                Some(s) => s.1.push(v.clone()),
                None => sets.push((*id, vec![v.clone()])),
            }
        }
        fn set(sets: &mut Vec<(u8, Vec<Vec<u8>>)>, id: u8, v: Vec<Vec<u8>>) {
            sets.retain(|s| s.0 != id);
            sets.push((id, v));
        }
        for (f, d) in &xmp.dates {
            let (date, time) = f.datasets();
            set(&mut sets, date, vec![d.date.clone().into_bytes()]);
            sets.retain(|s| s.0 != time);
            if let Some(t) = &d.time {
                set(&mut sets, time, vec![format!("{t}{}", d.zone).into_bytes()]);
            }
        }
        for (f, v) in &xmp.texts {
            let id = f.datasets().0;
            let v: Vec<Vec<u8>> = v.iter().map(|t| t.clone().into_bytes()).collect();
            match f {
                // The record's headline stays.
                Field::Dataset(105) if sets.iter().any(|s| s.0 == 105) => {}
                Field::Dataset(n) if *n != 5 && sets.iter().any(|s| s.0 == *n && s.1 != v) => {
                    return Err(unsupported("an XMP property that says otherwise than its IPTC record"));
                }
                _ => set(&mut sets, id, v),
            }
        }
        // The Exif's own; a time that says the same keeps its zone.
        let text = |v: &Value| v.2[..v.2.len() - 1].to_vec();
        for f in [Field::Description, Field::Artist, Field::Copyright] {
            if let Some(v) = main.get(&f.tag()).filter(|_| own.contains(&f.tag())) {
                let (id, v) = (f.datasets().0, text(v));
                // Artists in one entry are several bylines, but for one that
                // is the record's with another record's digest.
                let is_record = self.stale && sets.iter().any(|s| s.0 == id && s.1 == [v.as_slice()]);
                let all: Vec<_> = if f == Field::Artist && !is_record {
                    String::from_utf8_lossy(&v).split("; ").filter(|t| !t.is_empty()).map(|t| t.as_bytes().to_vec()).collect()
                } else {
                    vec![v]
                };
                if all.is_empty() {
                    return Err(unsupported("an artist of only separators in its Exif, beside Photoshop resources"));
                }
                set(&mut sets, id, all);
            }
        }
        for f in [Field::Original, Field::Digitized] {
            if let Some(v) = exif.get(&f.tag()).filter(|_| own.contains(&f.tag())) {
                let t: Vec<u8> = text(v).into_iter().filter(u8::is_ascii_digit).collect();
                let ((date, time), (d, t)) = (f.datasets(), t.split_at(8));
                let same = |id: u8, v: &[u8]| sets.iter().any(|s| s.0 == id && s.1.len() == 1 && s.1[0].starts_with(v));
                if !(same(date, d) && same(time, t)) {
                    set(&mut sets, date, vec![d.to_vec()]);
                    set(&mut sets, time, vec![t.to_vec()]);
                }
            }
        }
        if sets.iter().any(|s| s.1.iter().any(|v| !v.is_ascii())) {
            return Err(unsupported("IPTC text other than ASCII"));
        }
        if sets.is_empty() && self.apart {
            return Ok(None);
        }
        // The name of a clipping path.
        if self.resources.iter().any(|r| r.0 == 0xbb7) {
            return Err(unsupported("a clipping path's name in its Photoshop resources"));
        }
        // The order of three datasets or more depends on which they are.
        let mut ids: Vec<u8> = sets.iter().map(|s| s.0).collect();
        ids.sort();
        let order: Vec<u8> = match ids.as_slice() {
            [] | [_] => ids,
            [62, 63] => vec![62, 63],
            [55, 60] => vec![60, 55],
            [40, 103] => vec![103, 40],
            _ => return Err(unsupported("three IPTC datasets or more, or two whose order")),
        };
        let mut record = Vec::new();
        if !order.is_empty() {
            record.extend_from_slice(b"\x1c\x01\x5a\x00\x03\x1b\x25\x47\x1c\x02\x00\x00\x02\x00\x02");
        }
        for id in order {
            for v in sets.iter().filter(|s| s.0 == id).flat_map(|s| &s.1) {
                record.extend_from_slice(&[0x1c, 2, id]);
                record.extend_from_slice(&u16::try_from(v.len()).ok().filter(|l| *l < 0x8000).ok_or_else(|| unsupported("an IPTC text this long"))?.to_be_bytes());
                record.extend_from_slice(v);
            }
        }
        let digest = crate::md5::digest(&record);
        let mut out = Vec::new();
        let mut add = |id: u16, name: &[u8], data: &[u8], pad: bool| {
            out.extend_from_slice(b"8BIM");
            out.extend_from_slice(&id.to_be_bytes());
            out.extend_from_slice(name);
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            out.extend_from_slice(data);
            if pad && data.len() % 2 == 1 {
                out.push(0);
            }
        };
        for (id, name, data) in &self.resources {
            match id {
                // The record's padding comes last of all.
                0x404 if !self.apart => add(0x404, name, &record, false),
                0x425 if !self.apart && !record.is_empty() => add(0x425, name, &digest, true),
                _ => add(*id, name, data, true),
            }
        }
        // An added record's padding is part of it.
        let padded = record.len() % 2 == 1;
        if self.apart {
            record.resize(record.len().div_ceil(2) * 2, 0);
            add(0x404, &[0, 0], &record, false);
        } else if padded {
            out.push(0);
        }
        Ok(Some(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Entry = (u16, u16, u32, Vec<u8>);

    /// Numbers in one byte order.
    #[derive(Clone, Copy)]
    struct Order(bool);

    impl Order {
        fn short(self, v: u16) -> Vec<u8> {
            if self.0 { v.to_be_bytes() } else { v.to_le_bytes() }.to_vec()
        }

        fn long(self, v: u32) -> Vec<u8> {
            if self.0 { v.to_be_bytes() } else { v.to_le_bytes() }.to_vec()
        }

        fn longs(self, v: &[u32]) -> Vec<u8> {
            v.iter().flat_map(|v| self.long(*v)).collect()
        }

        /// An IFD at `at`, its values after it.
        fn ifd(self, at: usize, entries: &[Entry], next: usize) -> Vec<u8> {
            let mut table = self.short(entries.len() as u16);
            let mut data = Vec::new();
            for (tag, typ, count, v) in entries {
                table.extend([self.short(*tag), self.short(*typ), self.long(*count)].concat());
                if v.len() <= 4 {
                    let mut v = v.clone();
                    v.resize(4, 0);
                    table.extend(v);
                } else {
                    table.extend(self.long((at + 2 + 12 * entries.len() + 4 + data.len()) as u32));
                    data.extend_from_slice(v);
                }
            }
            table.extend(self.long(next as u32));
            table.extend(data);
            table
        }
    }

    fn text(tag: u16, t: &str) -> Entry {
        (tag, 2, t.len() as u32 + 1, [t.as_bytes(), b"\0"].concat())
    }

    /// Where the parts of [`tiff`] are.
    struct Places {
        exif: usize,
        gps: usize,
        interoperability: usize,
        thumbnail: usize,
    }

    /// A TIFF with each of the IFDs and kinds of entries that are read.
    fn tiff(o: Order) -> (Vec<u8>, Places) {
        let picture = b"\xff\xd8\xff\xd9";
        let exif = |interoperability: usize| {
            vec![
                (0x829a, 5, 1, o.longs(&[1, 60])),
                (0x9000, 7, 4, b"0230".to_vec()),
                text(0x9003, "2026:12:28 13:14:15"),
                (0x9204, 10, 1, o.longs(&[-1i32 as u32, 3])),
                (0x9286, 7, 11, b"ASCII\0\0\0own".to_vec()),
                (0xa002, 3, 1, o.short(16)),
                (0xa005, 4, 1, o.long(interoperability as u32)),
            ]
        };
        let gps = [(7, 5, 3, o.longs(&[13, 1, 14, 1, 15, 1])), text(0x1d, "2026:12:28")];
        let main = |exif: usize, gps: usize| {
            vec![
                text(0x10e, "a drawing"),
                (0x112, 3, 1, o.short(6)),
                (0x11a, 5, 1, o.longs(&[72, 1])),
                text(0x8298, "nobody"),
                (0x8769, 4, 1, o.long(exif as u32)),
                (0x8825, 4, 1, o.long(gps as u32)),
            ]
        };
        let third = |at: usize| [(0x103, 3, 1, o.short(6)), (0x201, 4, 1, o.long(at as u32)), (0x202, 4, 1, o.long(picture.len() as u32))];
        let len = |entries: &[Entry]| o.ifd(0, entries, 0).len();
        let exif_at = 8 + len(&main(0, 0));
        let gps_at = exif_at + len(&exif(0));
        let interoperability = gps_at + len(&gps);
        let other = [text(1, "R98")];
        let thumbnail = interoperability + len(&other);
        let mut b = if o.0 { b"MM\0\x2a".to_vec() } else { b"II\x2a\0".to_vec() };
        b.extend(o.long(8));
        b.extend(o.ifd(8, &main(exif_at, gps_at), thumbnail));
        b.extend(o.ifd(exif_at, &exif(interoperability), 0));
        b.extend(o.ifd(gps_at, &gps, 0));
        b.extend(o.ifd(interoperability, &other, 0));
        b.extend(o.ifd(thumbnail, &third(thumbnail + len(&third(0))), 0));
        b.extend_from_slice(picture);
        (b, Places { exif: exif_at, gps: gps_at, interoperability, thumbnail })
    }

    fn xmp(properties: &str) -> Vec<u8> {
        let packet = format!(
            "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description \
             xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\">{properties}</rdf:Description></rdf:RDF></x:xmpmeta>"
        );
        [XMP_HEADER, packet.as_bytes()].concat()
    }

    fn resources() -> Vec<u8> {
        let record = b"\x1c\x02\x00\x00\x02\x00\x02\x1c\x02\x78\x00\x03own";
        let mut b = b"8BIM\x03\xed\0\0\0\0\0\x04\x00\x48\x00\x00".to_vec();
        b.extend_from_slice(b"8BIM\x04\x04\x03abc\0\0\0");
        b.push(record.len() as u8);
        b.extend_from_slice(record);
        b.push(0);
        b.extend_from_slice(b"8BIM\x04\x25\0\0\0\0\0\x10");
        b.extend(crate::md5::digest(record));
        b
    }

    fn exif(tiff: &[u8]) -> (u8, Vec<u8>) {
        (0xe1, [b"Exif\0\0", tiff].concat())
    }

    /// A JPEG of 16 by 16 pixels with the segments before its tables, which
    /// needn't be a picture's.
    fn jpeg(segments: &[(u8, Vec<u8>)]) -> Vec<u8> {
        let mut j = vec![0xff, 0xd8];
        segments.iter().for_each(|(m, b)| j.extend(segment(*m, b).unwrap()));
        j.extend(segment(0xdb, &[1; 65]).unwrap());
        j.extend(segment(0xc0, &[8, 0, 16, 0, 16, 1, 1, 0x11, 0]).unwrap());
        j.extend(segment(0xda, &[1, 1, 0, 0, 63, 0]).unwrap());
        j.extend([0x12, 0x34, 0xff, 0xd9]);
        j
    }

    /// The error for a TIFF.
    fn error(tiff: &[u8]) -> String {
        stored(&jpeg(&[exif(tiff)])).unwrap_err()
    }

    const OUTSIDE: &str = "points outside itself";

    /// What is stored can be read again, none of its places outside it.
    fn check(stored: Result<(Vec<u8>, u32, u32, u16), String>) -> bool {
        let Ok((j, w, h, o)) = stored else { return false };
        assert_eq!((w, h), (16, 16));
        assert!((1..=8).contains(&o));
        let head = |i: usize| (j[i + 1], u16::from_be_bytes([j[i + 2], j[i + 3]]) as usize);
        let mut i = 2;
        while head(i).0 != 0xda {
            let (marker, len) = head(i);
            if marker == 0xe1 {
                let t = Tiff { b: &j[i + 10..i + 2 + len], big: true };
                let (entries, next) = t.ifd(8).unwrap();
                if let Some(e) = entries.iter().find(|e| e.0 == 0x8769) {
                    t.ifd(t.long(e.3) as usize).unwrap();
                }
                if next != 0 {
                    t.ifd(next).unwrap();
                }
            }
            i += 2 + len;
        }
        true
    }

    #[test]
    fn both_byte_orders_are_written_alike() {
        let [big, little] = [true, false].map(|big| stored(&jpeg(&[exif(&tiff(Order(big)).0)])).unwrap());
        assert_eq!(big, little);
        assert_eq!(big.3, 6);
        assert!(check(Ok(big)));
    }

    #[test]
    fn places_outside_the_exif_are_refused() {
        for o in [Order(true), Order(false)] {
            let (b, places) = tiff(o);
            // The places of the main IFD, the Exif, GPS, interoperability
            // and thumbnail's IFDs, a text's, a fraction's, and the
            // thumbnail's picture and its length.
            let entry = |ifd: usize, n: usize| ifd + 2 + 12 * n + 8;
            let all = [
                4,
                entry(8, 4),
                entry(8, 5),
                entry(places.exif, 6),
                8 + 2 + 12 * 6,
                entry(8, 0),
                entry(8, 2),
                entry(places.exif, 0),
                entry(places.gps, 0),
                entry(places.thumbnail, 1),
                entry(places.thumbnail, 2),
            ];
            for at in all {
                for v in [b.len() as u32 - 1, b.len() as u32, 0x7fff_ffff, 0x8000_0000, u32::MAX - 1, u32::MAX] {
                    let mut c = b.clone();
                    c[at..at + 4].copy_from_slice(&o.long(v));
                    assert!(error(&c).contains(OUTSIDE), "{at} {v:#x}: {}", error(&c));
                }
            }
        }
    }

    #[test]
    fn huge_counts_are_refused() {
        for o in [Order(true), Order(false)] {
            let (b, places) = tiff(o);
            for (ifd, n) in [(8, 0), (8, 2), (places.exif, 0), (places.exif, 4), (places.gps, 0), (places.interoperability, 0)] {
                for count in [0x1_0000, 0x1fff_ffff, 0x2000_0001, 0x8000_0000, u32::MAX] {
                    let mut c = b.clone();
                    c[ifd + 2 + 12 * n + 4..][..4].copy_from_slice(&o.long(count));
                    assert!(error(&c).contains(OUTSIDE), "{}", error(&c));
                }
            }
            for n in [255, u16::MAX] {
                let mut c = b.clone();
                c[8..10].copy_from_slice(&o.short(n));
                assert!(error(&c).contains("more than 254 entries"));
            }
        }
    }

    #[test]
    fn ifds_that_lead_back_are_read_once() {
        for o in [Order(true), Order(false)] {
            let (b, places) = tiff(o);
            let next = 8 + 2 + 12 * 6;
            let entry = |ifd: usize, n: usize| ifd + 2 + 12 * n + 8;
            // From, to, and what is refused.
            for (at, to, what) in [
                (next, 8, "a third IFD"),
                (places.thumbnail + 2 + 12 * 3, places.thumbnail, "a third IFD"),
                (places.thumbnail + 2 + 12 * 3, 8, "a third IFD"),
                (entry(8, 4), 8, "an orientation in the Exif IFD"),
            ] {
                let mut c = b.clone();
                c[at..at + 4].copy_from_slice(&o.long(to as u32));
                assert!(error(&c).contains(what), "{}", error(&c));
            }
            // GPS and the interoperability IFD's entries aren't used.
            for (at, to) in [(entry(8, 5), 8), (entry(places.exif, 6), places.exif), (entry(places.exif, 6), 8)] {
                let mut c = b.clone();
                c[at..at + 4].copy_from_slice(&o.long(to as u32));
                assert_eq!(stored(&jpeg(&[exif(&c)])), stored(&jpeg(&[exif(&b)])));
            }
        }
    }

    /// Each number of the Exif replaced by others, those that point at the
    /// IFDs, into them and over one another among them: an error or a file
    /// that can be read, and an end.
    #[test]
    fn no_number_of_the_exif_is_trusted() {
        for o in [Order(true), Order(false)] {
            let (b, places) = tiff(o);
            let n = b.len() as u32;
            let (mut good, mut refused) = (0, 0);
            for at in 0..b.len() - 1 {
                let longs = [0, 1, 2, 7, 8, 9, 10, places.exif as u32, places.gps as u32, places.thumbnail as u32, n / 2, n - 4, n - 1, n, n + 1, 0xffff, 0x7fff_ffff, 0x8000_0000, u32::MAX];
                let longs = longs.map(|v| o.long(v));
                let shorts = [0, 1, 2, 3, 5, 7, 12, 13, 129, 254, 255, 0x7fff, 0x8769, 0x8825, 0xffff].map(|v| o.short(v));
                for v in longs.iter().chain(&shorts) {
                    let mut c = b.clone();
                    let end = (at + v.len()).min(c.len());
                    c[at..end].copy_from_slice(&v[..end - at]);
                    if check(stored(&jpeg(&[exif(&c)]))) { good += 1 } else { refused += 1 }
                }
            }
            assert!(good > 1000 && refused > 1000, "{good} {refused}");
        }
    }

    #[test]
    fn a_file_cut_short_is_refused() {
        for o in [Order(true), Order(false)] {
            let b = tiff(o).0;
            // The Exif cut short in a whole segment. Its picture is last.
            for n in 0..b.len() {
                assert!(stored(&jpeg(&[exif(&b[..n])])).is_err(), "{n}");
            }
            // And the file.
            let j = jpeg(&[(0xe0, b"JFIF\0\x01\x01\0\0\x48\0\x48\0\0".to_vec()), exif(&b), (0xe1, xmp("<xmp:Rating>3</xmp:Rating>"))]);
            let scan = j.windows(2).rposition(|w| w == [0xff, 0xda]).unwrap();
            for n in 0..scan + 4 {
                assert!(stored(&j[..n]).is_err(), "{n}");
            }
            assert!(check(stored(&j)));
        }
    }

    #[test]
    fn lengths_of_segments_are_checked() {
        let j = jpeg(&[exif(&tiff(Order(true)).0), (0xed, [PHOTOSHOP, &resources()].concat())]);
        // A length may also be up to a later segment.
        let starts: Vec<usize> = [0xed, 0xdb, 0xc0, 0xda].iter().map(|m| j.windows(2).rposition(|w| w == [0xff, *m]).unwrap()).collect();
        for at in [4, j.windows(2).position(|w| w == [0xff, 0xed]).unwrap() + 2] {
            for len in 0..=u16::MAX {
                let mut c = j.clone();
                c[at..at + 2].copy_from_slice(&len.to_be_bytes());
                assert!(!check(stored(&c)) || starts.contains(&(at + len as usize)), "{at} {len}");
            }
        }
    }

    #[test]
    fn several_segments_are_refused() {
        let e = exif(&tiff(Order(false)).0);
        let x = (0xe1, xmp("<xmp:Rating>3</xmp:Rating>"));
        let extended = |guid: u8, size: u32, at: u32| {
            let head = [b"http://ns.adobe.com/xmp/extension/\0".as_slice(), &[guid; 32], &size.to_be_bytes(), &at.to_be_bytes()].concat();
            (0xe1, [head, b"<x:xmpmeta".to_vec()].concat())
        };
        for (segments, what) in [
            (vec![e.clone(), e.clone()], "two segments of Exif"),
            (vec![e.clone(), exif(b"")], "two segments of Exif"),
            (vec![x.clone(), e.clone(), x.clone()], "two segments of XMP"),
            (vec![x.clone(), extended(b'A', 10, 0)], "extended XMP"),
            (vec![x.clone(), extended(b'A', u32::MAX, u32::MAX), extended(b'B', 0, 5)], "extended XMP"),
            (vec![(0xe1, b"http://ns.adobe.com/xmp/extension/".to_vec())], "extended XMP"),
            (vec![(0xe1, XMP_HEADER.to_vec())], "XMP after another header"),
        ] {
            let error = stored(&jpeg(&segments)).unwrap_err();
            assert!(error.contains(what), "{error}");
        }
        // Others are dropped, however many.
        let many: Vec<_> = (0..2000).map(|k| (0xe1, vec![b'E'; k % 7])).chain([e.clone(), x]).collect();
        assert_eq!(stored(&jpeg(&many)), stored(&jpeg(&[e])));
    }

    /// Each byte of Photoshop's resources replaced by others, and each end.
    #[test]
    fn no_length_of_the_resources_is_trusted() {
        let r = resources();
        let of = |r: &[u8]| stored(&jpeg(&[(0xed, [PHOTOSHOP, r].concat())]));
        assert!(check(of(&r)));
        for at in 0..r.len() {
            for v in 0..=255 {
                let mut c = r.clone();
                c[at] = v;
                check(of(&c));
            }
            // It may end after a resource.
            assert!([0, 16, 46].contains(&at) || of(&r[..at]).is_err(), "{at}");
        }
        for len in [0x7fff_ffffu32, 0x8000_0000, u32::MAX - 9, u32::MAX] {
            let mut c = r.clone();
            c[8..12].copy_from_slice(&len.to_be_bytes());
            assert!(of(&c).is_err());
        }
    }

    /// XMP that isn't well-formed, or is nested as deep as a segment holds.
    #[test]
    fn xmp_may_be_anything() {
        let of = |x: Vec<u8>| stored(&jpeg(&[(0xe1, x)]));
        let good = xmp("<xmp:CreatorTool>own</xmp:CreatorTool>");
        assert!(check(of(good.clone())));
        for at in XMP_HEADER.len()..good.len() {
            assert!(of(good[..at].to_vec()).is_err(), "{at}");
            for v in [0, b'<', b'>', b'"', b'&', b'/', 0x80, 0xff] {
                let mut c = good.clone();
                c[at] = v;
                check(of(c));
            }
        }
        // With what looks like an end or a start and isn't one, too.
        for (deep, ends) in [("<a>", true), ("<xmp:CreatorTool>", true), ("<a>", false), ("<a><!--></a>-->", false), ("<a b=\"/>\">", false), ("<a b='\"'><![CDATA[</a>]]>", false), ("<a><?b </a>?>", false)] {
            let nested = if ends {
                let n = 60_000 / (2 * deep.len() + 1);
                [deep.repeat(n), deep.replace('<', "</").repeat(n)].concat()
            } else {
                deep.repeat(60_000 / deep.len())
            };
            assert!(of(xmp(&nested)).unwrap_err().contains("nested this deep"), "{deep}");
        }
        let wide = "<!--<a>--><xmp:Rating a='>'/>".repeat(2000);
        assert!(!is_deep(&wide));
        let twice = format!("<xmp:CreatorTool {}/>", (0..6000).map(|k| format!("a{k}=\"\" ")).collect::<String>());
        assert!(of(xmp(&twice[..60_000.min(twice.len())])).is_err());
        let ends_first = [XMP_HEADER, b"</x:xmpmeta><x:xmpmeta>"].concat();
        assert!(of(ends_first).is_err());
    }
}
