//! Clean-room `actool` for Linux; see docs/clean-room/actool.md. Strict by
//! default: its output is Xcode's byte for byte, or the build fails. Each
//! deviation can be accepted on its own (see [`relaxed`]): Icon Composer
//! documents rendered flat, and catalogs handed to xcbuild's actool.

mod bom;
mod car;
mod cgraster;
mod cgstroke;
mod cgthin;
mod clips;
mod colorset;
mod colorsync;
mod colour;
mod data_utis;
mod dataset;
mod derived;
mod directions;
mod deep;
mod dmp2;
mod flattened;
mod glass;
mod glass_data;
mod gradient;
mod icon;
mod iconset;
mod md5;
mod image;
mod output;
mod pathraster;
mod imageset;
mod jpeg;
mod launchimage;
mod pdf;
mod pdfimage;
mod photo;
mod qsort;
mod shading;
mod sheet;
mod stack;
mod svgfills;
mod symbol;
mod texture;
mod threads;
mod thumbnail;
mod vector;
mod xml;

use cf::Value;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(Default)]
struct Options {
    compile: Option<PathBuf>,
    output_format: String,
    platform: String,
    minimum_deployment_target: String,
    app_icon: Option<String>,
    target_devices: Vec<String>,
    partial_info_plist: Option<PathBuf>,
    inputs: Vec<PathBuf>,
    /// `--compress-pngs`: a device build's bundle icons as CgBI PNGs.
    compress_pngs: bool,
    /// Icon Composer documents rendered flat; see [`relaxed`].
    relax_icon_composer: bool,
    /// Vector images' bitmaps drawn by this actool; see [`relaxed`].
    relax_vector: bool,
    /// Texture sets' smaller levels and ASTC by this actool; see [`relaxed`].
    relax_texture: bool,
    /// `--launch-image`: the launch image set the bundle gets.
    launch_image: Option<String>,
    /// That set's `UILaunchImages`, for the partial Info.plist.
    launch_entries: std::cell::RefCell<Vec<Value>>,
    /// The sticker icon set `--app-icon` names, for the partial Info.plist.
    sticker_icon: std::cell::RefCell<Option<String>>,
    /// `--alternate-app-icon`s, in the order given.
    alternate_icons: Vec<String>,
    /// The catalogs' warnings, as Xcode prints them.
    warnings: std::cell::RefCell<Vec<String>>,
}

/// Whether a deviation from Xcode's output is accepted: strict, the default,
/// accepts none. `RULES_APPLECROSS_RELAX_<DEVIATION>=1`
/// (`--config=relax_actool_<deviation>`) accepts one, and
/// RULES_APPLECROSS_RESOURCE_OUTPUT_MODE=relaxed (`--config=relaxed`) all.
fn relaxed(deviation: &str) -> bool {
    std::env::var(format!("RULES_APPLECROSS_RELAX_{deviation}")).is_ok_and(|v| v == "1")
        || std::env::var("RULES_APPLECROSS_RESOURCE_OUTPUT_MODE").is_ok_and(|v| v == "relaxed")
}

/// Says that `what` may differ from Xcode's, which this actool isn't sure of:
/// a warning, or an error with `RULES_APPLECROSS_STRICT_ACTOOL_VECTOR=1`
/// (`--config=strict_actool_vector`), for who wants Xcode's bytes or nothing.
fn in_doubt(what: &str) -> Result<(), String> {
    if std::env::var("RULES_APPLECROSS_STRICT_ACTOOL_VECTOR").is_ok_and(|v| v == "1") {
        return Err(format!("{what}; without --config=strict_actool_vector it compiles with a warning"));
    }
    threads::say(format!("warning: {what}"));
    Ok(())
}

fn parse(args: Vec<String>) -> Result<Options, String> {
    let mut o = Options {
        output_format: "xml1".into(),
        relax_icon_composer: relaxed("ACTOOL_ICON_COMPOSER"),
        relax_vector: relaxed("ACTOOL_VECTOR"),
        relax_texture: relaxed("ACTOOL_TEXTURE"),
        ..Default::default()
    };
    crate::dmp2::relax_storage(relaxed("ACTOOL_STORAGE"));
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        let mut value = |name: &str| it.next().ok_or_else(|| format!("{name} needs a value"));
        match a.as_str() {
            "--compile" => o.compile = Some(PathBuf::from(value(&a)?)),
            "--output-format" => o.output_format = value(&a)?,
            "--platform" => o.platform = value(&a)?,
            "--minimum-deployment-target" => o.minimum_deployment_target = value(&a)?,
            "--app-icon" => o.app_icon = Some(value(&a)?),
            "--target-device" => o.target_devices.push(value(&a)?),
            "--output-partial-info-plist" => o.partial_info_plist = Some(PathBuf::from(value(&a)?)),
            "--compress-pngs" => o.compress_pngs = true,
            "--errors" | "--warnings" | "--notices" => {}
            "--launch-image" => o.launch_image = Some(value(&a)?),
            "--alternate-app-icon" => o.alternate_icons.push(value(&a)?),
            "--accent-color" | "--widget-background-color" | "--sticker-pack-identifier-prefix"
            | "--stickers-icon-role" | "--filter-for-device-model" | "--filter-for-device-os-version" | "--product-type" | "--development-region" => {
                let v = value(&a)?;
                return Err(format!("{a} {v} is not supported by this actool"));
            }
            s if s.starts_with("--") => return Err(format!("{s} is not supported by this actool")),
            _ => o.inputs.push(PathBuf::from(a)),
        }
    }
    if o.compile.is_none() {
        return Err("--compile is required".into());
    }
    Ok(o)
}

/// CoreUI's 64-bit hash state for an asset name: a djb2 with seed 100823.
fn name_hash(name: &str) -> u64 {
    let mut h: u64 = 100_823;
    for &c in name.as_bytes() {
        h = h.wrapping_mul(33).wrapping_add(c as u64);
    }
    h
}

/// CoreUI's 16-bit name identifier for an asset name (docs/clean-room/actool.md):
/// the hash state folded by evaluating its four 16-bit limbs, low first,
/// as a base-33 polynomial.
fn hashed_identifier(name: &str) -> u16 {
    let h = name_hash(name);
    let limb = |k: u32| (h >> (16 * k)) & 0xffff;
    (limb(0).wrapping_mul(35937).wrapping_add(limb(1) * 1089).wrapping_add(limb(2) * 33).wrapping_add(limb(3)) & 0xffff) as u16
}

thread_local! {
    /// The names `assign_identifiers` was last given.
    static NAMES: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The identifiers `assign_identifiers` gave names whose hashed
    /// identifier was taken.
    static REPLACED_IDENTIFIERS: std::cell::RefCell<std::collections::HashMap<String, u16>> = std::cell::RefCell::new(std::collections::HashMap::new());
}

/// An asset name's identifier: the hashed one, or the one it was given
/// instead when that was taken (`assign_identifiers`).
///
/// Only on the main thread: a worker's map is empty.
fn name_identifier(name: &str) -> u16 {
    assert!(!threads::worker(), "{name}: its identifier asked for on a worker");
    REPLACED_IDENTIFIERS.with(|m| m.borrow().get(name).copied()).unwrap_or_else(|| hashed_identifier(name))
}

/// Gives a catalog's names their identifiers as Xcode does when hashed
/// identifiers collide (docs/clean-room/actool.md "Names whose identifiers
/// ... are alike"): names in byte order; a name whose hashed identifier is
/// taken, by an earlier name's identifier or replacement, gets the hash
/// state's four 16-bit limbs XORed together plus one, and one more for each
/// time that is taken too. Established over 257 colliding names (probes of
/// 2026-12-07 and Xcode's compile of a 3,000-image sprite atlas).
fn assign_identifiers(names: &[String]) {
    assert!(!threads::worker(), "identifiers given on a worker");
    let mut sorted: Vec<&String> = names.iter().collect();
    sorted.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
    sorted.dedup();
    let mut taken = std::collections::HashSet::new();
    let mut replaced = std::collections::HashMap::new();
    for name in sorted {
        let hashed = hashed_identifier(name);
        let mut id = hashed;
        if !taken.insert(id) {
            let h = name_hash(name);
            id = ((h ^ (h >> 16) ^ (h >> 32) ^ (h >> 48)) & 0xffff) as u16;
            id = id.wrapping_add(1);
            while !taken.insert(id) {
                id = id.wrapping_add(1);
            }
        }
        if id != hashed {
            replaced.insert(name.clone(), id);
        }
    }
    REPLACED_IDENTIFIERS.with(|m| *m.borrow_mut() = replaced);
    NAMES.with(|n| *n.borrow_mut() = names.to_vec());
}

/// Gives identifiers anew to the names that have them and `more`.
fn assign_more_identifiers(more: Vec<String>) {
    let mut names = NAMES.with(|n| n.borrow().clone());
    names.extend(more);
    assign_identifiers(&names);
}

struct IconImage {
    file: PathBuf,
    filename: String,
    idiom: String,
    platform: Option<String>,
    size: String,
    /// Its appearance: none, or `luminosity` dark or tinted, or something
    /// else (`None`).
    appearance: Option<u16>,
}

pub(crate) fn read_json(path: &Path) -> Result<serde_json::Value, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// What a catalog holds, as far as this actool compiles it.
#[derive(Default)]
struct Scan {
    /// App icon sets by name.
    icon_sets: Vec<(String, PathBuf)>,
    /// tvOS brand assets and visionOS solid image stacks, by name.
    brand_assets: Vec<(String, PathBuf)>,
    /// Icon families (`.iconset` folders), by name.
    icon_families: Vec<(String, PathBuf)>,
    solid_stacks: Vec<(String, PathBuf)>,
    /// tvOS image stacks Xcode checks: those by themselves and those in
    /// brand assets, whether or not the brand assets list them.
    image_stacks: Vec<PathBuf>,
    /// Image sets by name.
    image_sets: Vec<(String, PathBuf)>,
    /// Colour sets with colours, by name.
    color_sets: Vec<(String, PathBuf)>,
    /// Data sets by name.
    data_sets: Vec<(String, PathBuf)>,
    /// Launch image sets by name.
    launch_images: Vec<(String, PathBuf)>,
    /// Messages extensions' sticker icon sets by name.
    sticker_icons: Vec<(String, PathBuf)>,
    /// Sprite atlases.
    atlases: Vec<imageset::Atlas>,
    /// Symbol sets with a symbol, by name.
    symbol_sets: Vec<(String, PathBuf)>,
    /// Texture sets, by name.
    texture_sets: Vec<(String, PathBuf)>,
    /// Why each asset of a kind or form this actool doesn't compile isn't
    /// among them.
    refused: Vec<String>,
}

/// Whether Xcode stores a legacy rendition beside each image, for a
/// deployment target before 2019's systems: iOS and tvOS 13, watchOS 6,
/// macOS 10.15 (an image set at each side of each, for each platform;
/// colours and data are unchanged).
fn legacy_images(platform: &str, target: &str) -> bool {
    let mut parts = target.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    let (major, minor) = (parts.next().unwrap_or(0), parts.next().unwrap_or(0));
    match platform {
        "ios" | "atv" => major < 13,
        "watch" => major < 6,
        "macosx" => (major, minor) < (10, 15),
        _ => false,
    }
}

/// Whether the inputs hold an Icon Composer document.
fn document_inputs(o: &Options) -> bool {
    o.inputs.iter().any(|p| p.extension().is_some_and(|e| e == "icon"))
}

pub(crate) fn has_entries(contents: &serde_json::Value, list: &str, field: &str) -> bool {
    contents[list].as_array().is_some_and(|items| items.iter().any(|i| !i[field].is_null()))
}


/// Lists a catalog's assets, and those of kinds this actool doesn't compile. A
/// color set without colour components compiles to nothing, as in Xcode.
fn scan(catalogs: &[PathBuf]) -> Result<Scan, String> {
    let mut found = Scan::default();
    for catalog in catalogs {
        scan_dir(catalog, "", true, &mut found)?;
    }
    Ok(found)
}

/// Image sets named alike, in several catalogs or in folders without a
/// namespace: Xcode compiles one of them, warning of each (17 probes). Which
/// one follows no order of their paths probed (likely the file system's
/// own), so they're compiled only when their files are identical, when the
/// one kept makes no difference.
fn one_image_set_per_name(catalogs: &[PathBuf], sets: &mut Vec<(String, PathBuf)>, warnings: &mut Vec<String>, refused: &mut Vec<String>) -> Result<(), String> {
    let mut kept: Vec<(String, PathBuf)> = Vec::new();
    for (name, path) in std::mem::take(sets) {
        match kept.iter().find(|(n, _)| *n == name) {
            None => kept.push((name, path)),
            Some((_, first)) => {
                if files(first)? != files(&path)? {
                    refused.push(format!("image sets named alike (\"{name}\") with different contents are not supported by this actool: which one Xcode keeps isn't established"));
                    continue;
                }
                for p in [first.clone(), path] {
                    let line = warning_line(catalogs, &p, &name);
                    if !warnings.contains(&line) {
                        warnings.push(line);
                    }
                }
            }
        }
    }
    *sets = kept;
    Ok(())
}

/// A set's files, by name relative to it, with their bytes.
fn files(dir: &Path) -> Result<Vec<(PathBuf, Vec<u8>)>, String> {
    let mut out = Vec::new();
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?.filter_map(|e| e.ok().map(|e| e.path())).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            out.extend(files(&p)?.into_iter().map(|(n, b)| (Path::new(p.file_name().unwrap()).join(n), b)));
        } else {
            out.push((PathBuf::from(p.file_name().unwrap()), std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?));
        }
    }
    Ok(out)
}

/// Xcode's warning of an image set whose name another uses: its catalog's
/// absolute path, then the set's within it.
fn warning_line(catalogs: &[PathBuf], set: &Path, name: &str) -> String {
    let (catalog, inner) = catalogs.iter().find_map(|c| set.strip_prefix(c).ok().map(|i| (c, i))).unwrap_or((&catalogs[0], set));
    // Joined to the working directory as the shell names it (PWD), not
    // with its links resolved.
    let base = std::env::var_os("PWD").map(PathBuf::from).filter(|p| p.is_absolute()).or_else(|| std::env::current_dir().ok());
    let catalog = match base {
        Some(b) if catalog.is_relative() => b.join(catalog),
        _ => catalog.clone(),
    };
    format!("{}:./{}: warning: The image set name \"{name}\" is used by multiple image sets.", catalog.display(), inner.display())
}

/// Image stacks listing fewer than two layers: Xcode reports an error for
/// each, which fails rules_apple's build, on every platform and whether or
/// not --app-icon names it or its brand assets list it. It counts the layers
/// listed, with or without images (16 probes on iOS, tvOS and visionOS).
fn stack_layers(dir: &Path, kind: &str) -> Result<(), String> {
    let name = dir.file_stem().unwrap().to_string_lossy();
    let contents = read_json(&dir.join("Contents.json"))?;
    if contents["layers"].as_array().map_or(0, Vec::len) < 2 {
        return Err(format!("{}: error: The {kind} “{name}” must have at least 2 layers.", dir.display()));
    }
    let size = match dir.parent().filter(|_| kind == "image stack" && in_brand_assets(dir)).map(|p| p.join("Contents.json")).filter(|p| p.is_file()) {
        None if kind == "image stack" => {
            stack::check_last_layer(dir, None, false)?;
            return Ok(());
        }
        None => (512, 512),
        Some(brand) => {
            // A stack its brand assets don't list has no size of theirs.
            let assets = read_json(&brand)?["assets"].as_array().cloned().unwrap_or_default();
            let own = assets.iter().find(|a| a["filename"].as_str().is_some_and(|f| dir.ends_with(f)));
            let Some(size) = own.and_then(|a| a["size"].as_str()).and_then(|s| s.split_once('x')).and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))) else {
                return Err(format!("{}: an image stack its brand assets don't list is not supported by this actool", dir.display()));
            };
            size
        }
    };
    stack::check_last_layer(dir, Some(size), kind != "image stack")?;
    Ok(())
}

/// A catalog's directory, or a folder in it: image sets in folders are named
/// with the folder's name and a slash when it provides a namespace.
fn scan_dir(dir: &Path, prefix: &str, top: bool, found: &mut Scan) -> Result<(), String> {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .map(|e| e.map(|e| e.path()).map_err(|e| e.to_string()))
        .collect::<Result<_, _>>()?;
    entries.sort();
    for p in entries {
        if let Err(e) = scan_asset(p, prefix, top, found) {
            found.refused.push(e);
        }
    }
    Ok(())
}

/// One of a directory's assets, or a folder with more.
fn scan_asset(p: PathBuf, prefix: &str, top: bool, found: &mut Scan) -> Result<(), String> {
    let name = p.file_name().unwrap().to_string_lossy().into_owned();
    // Xcode ignores files that aren't assets, such as a README beside
    // them (three probes).
    if name == "Contents.json" || name.starts_with('.') || p.is_file() {
        return Ok(());
    }
    // It ignores image, colour and data sets without a Contents.json too
    // (three probes); an app icon set without one is an empty set.
    if [".imageset", ".colorset", ".dataset"].iter().any(|e| name.ends_with(e)) && !p.join("Contents.json").is_file() {
        return Ok(());
    }
    match name.rsplit_once('.') {
        Some((stem, "imageset")) => found.image_sets.push((format!("{prefix}{stem}"), p)),
        Some((_, "colorset")) if !has_entries(&read_json(&p.join("Contents.json"))?, "colors", "color") => {}
        Some((stem, "colorset")) => found.color_sets.push((format!("{prefix}{stem}"), p)),
        Some((stem, "dataset")) => found.data_sets.push((format!("{prefix}{stem}"), p)),
        Some((stem, "appiconset")) if prefix.is_empty() => found.icon_sets.push((stem.to_string(), p)),
        Some((stem, "iconset")) if prefix.is_empty() => found.icon_families.push((stem.to_string(), p)),
        Some((stem, "brandassets")) if top => {
            let mut stacks: Vec<PathBuf> = std::fs::read_dir(&p)
                .map_err(|e| format!("{}: {e}", p.display()))?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|s| s.extension().is_some_and(|e| e == "imagestack") && s.is_dir())
                .collect();
            stacks.sort();
            found.image_stacks.extend(stacks);
            found.brand_assets.push((stem.to_string(), p));
        }
        Some((_, "imagestack")) if prefix.is_empty() => found.image_stacks.push(p),
        Some((stem, "solidimagestack")) if top => found.solid_stacks.push((stem.to_string(), p)),
        Some((stem, "launchimage")) if top => found.launch_images.push((stem.to_string(), p)),
        Some((stem, "stickersiconset")) if top => found.sticker_icons.push((stem.to_string(), p)),
        // A symbol set without a symbol (Xcode's Accessory Setup
        // Extension template's) compiles to nothing, beside other assets
        // too (two probes, with and without a symbols list); one with an
        // SF Symbols template isn't compiled as Xcode compiles it.
        Some((_, "symbolset")) if !p.join("Contents.json").is_file() || !has_entries(&read_json(&p.join("Contents.json"))?, "symbols", "filename") => {}
        Some((stem, "symbolset")) => found.symbol_sets.push((format!("{prefix}{stem}"), p)),
        Some((stem, "textureset")) => found.texture_sets.push((format!("{prefix}{stem}"), p)),
        // A sprite atlas holds image sets, named with its folder's prefix
        // but not its own name (a probe in a namespacing folder).
        Some((stem, "spriteatlas")) => {
            let mut members = Vec::new();
            let mut inner: Vec<PathBuf> = std::fs::read_dir(&p)
                .map_err(|e| format!("{}: {e}", p.display()))?
                .map(|e| e.map(|e| e.path()).map_err(|e| e.to_string()))
                .collect::<Result<_, _>>()?;
            inner.sort();
            for m in inner {
                let n = m.file_name().unwrap().to_string_lossy().into_owned();
                if n.starts_with('.') || m.is_file() {
                    continue;
                }
                match n.rsplit_once('.') {
                    Some((s, "imageset")) if m.join("Contents.json").is_file() => members.push((format!("{prefix}{s}"), m)),
                    Some((_, "imageset")) => {}
                    _ => return Err(format!("{}: anything but image sets in a sprite atlas is not supported by this actool", m.display())),
                }
            }
            found.atlases.push(imageset::Atlas { name: format!("{prefix}{stem}"), dir: p, members });
        }
        // A complication set compiles to nothing, its images too, for
        // every platform (two probes of empty sets, watchOS; rules_apple's
        // set of images for iOS, tvOS, watchOS and macOS).
        Some((_, "complicationset")) => {}
        // A sticker pack compiles to nothing with rules_apple's arguments
        // (--include-sticker-content, --stickers-icon-role extension and
        // a --sticker-pack-identifier-prefix), in a .xcstickers or
        // .xcassets catalog, beside its icon set or not, for the
        // simulator or a device, from iOS 10 (probes of Xcode's empty
        // template and of two stickers). Xcode reads its stickers'
        // Contents.json, warning when one isn't JSON: refused here.
        Some((_, "stickerpack")) => sticker_pack(&p)?,
        None if p.is_dir() => {
            // A folder: its Contents.json may say it provides a namespace.
            let contents = p.join("Contents.json");
            let mut namespace = false;
            if contents.is_file() {
                let j = read_json(&contents)?;
                for (k, v) in j.as_object().into_iter().flatten() {
                    match (k.as_str(), v) {
                        ("info", _) => {}
                        ("properties", serde_json::Value::Object(props)) => {
                            for (pk, pv) in props {
                                match (pk.as_str(), pv.as_bool()) {
                                    ("provides-namespace", Some(b)) => namespace = b,
                                    _ => return Err(format!("{}: the folder property {pk} is not supported by this actool", p.display())),
                                }
                            }
                        }
                        _ => return Err(format!("{}: the {k} key of a folder is not supported by this actool", p.display())),
                    }
                }
            }
            let inner = if namespace { format!("{prefix}{name}/") } else { prefix.to_string() };
            scan_dir(&p, &inner, false, found)?;
        }
        _ => return Err(format!("{}: this kind of asset is not supported by this actool yet", p.display())),
    }
    Ok(())
}

/// A sticker pack, which compiles to nothing: its Contents.json and its
/// stickers' are JSON (Xcode warns about one that isn't), and it holds
/// stickers alone (sequences and others aren't established).
fn sticker_pack(pack: &Path) -> Result<(), String> {
    let json = |dir: &Path| -> Result<(), String> {
        let contents = dir.join("Contents.json");
        if contents.is_file() {
            read_json(&contents)?;
        }
        Ok(())
    };
    json(pack)?;
    let mut inner: Vec<PathBuf> = std::fs::read_dir(pack).map_err(|e| format!("{}: {e}", pack.display()))?.map(|e| e.map(|e| e.path()).map_err(|e| e.to_string())).collect::<Result<_, _>>()?;
    inner.sort();
    for s in inner {
        let n = s.file_name().unwrap().to_string_lossy().into_owned();
        if n.starts_with('.') || s.is_file() {
            continue;
        }
        if !n.ends_with(".sticker") {
            return Err(format!("{}: anything but stickers in a sticker pack is not supported by this actool", s.display()));
        }
        json(&s)?;
    }
    Ok(())
}

/// "Xcode 27.2 (27B52)", from the Xcode whose SDK the build targets; refused
/// for an Xcode whose library versions (car::library_versions) aren't
/// known, which this actool would record wrongly, unless
/// `--config=relax_xcode_version` accepts the nearest known Xcode's.
fn xcode_identity() -> Result<String, String> {
    let developer = std::env::var("DEVELOPER_DIR").unwrap_or_else(|_| "/Applications/Xcode.app/Contents/Developer".into());
    let plist = Path::new(&developer).join("../version.plist");
    let v = std::fs::read(&plist).ok().and_then(|b| Value::parse(&b).ok());
    let short = v.as_ref().and_then(|v| v.get("CFBundleShortVersionString")).and_then(|x| x.as_str()).unwrap_or("27.0").to_string();
    let build = v.as_ref().and_then(|v| v.get("ProductBuildVersion")).and_then(|x| x.as_str()).unwrap_or("27A266a").to_string();
    if car::library_versions(&short).is_none() && !relaxed("XCODE_VERSION") {
        return Err(format!("Xcode {short} ({build}) is not supported by this actool: it writes the catalogs of Xcode 27.0, 27.2 and 27.3 (--config=relax_xcode_version records the nearest one's library versions)"));
    }
    Ok(format!("Xcode {short} ({build})"))
}

fn platform_name(platform: &str) -> Result<&'static str, String> {
    match platform {
        "iphoneos" | "iphonesimulator" => Ok("ios"),
        "watchos" | "watchsimulator" => Ok("watch"),
        "macosx" => Ok("macosx"),
        "appletvos" | "appletvsimulator" => Ok("atv"),
        "xros" | "xrsimulator" => Ok("vision"),
        other => Err(format!("--platform {other} is not supported by this actool")),
    }
}

fn icon_images(icon_dir: &Path) -> Result<Vec<IconImage>, String> {
    // A set without a Contents.json has no images (one probe).
    if !icon_dir.join("Contents.json").is_file() {
        return Ok(Vec::new());
    }
    let contents = read_json(&icon_dir.join("Contents.json"))?;
    // No images list is as an empty one (one probe).
    Ok(contents["images"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        // An image whose file is missing is left out (two probes).
        .filter(|i| i["filename"].as_str().is_some_and(|f| icon_dir.join(f).is_file()))
        .filter_map(|i| {
            Some(IconImage {
                filename: i["filename"].as_str()?.to_string(),
                file: icon_dir.join(i["filename"].as_str()?),
                idiom: i["idiom"].as_str().unwrap_or("universal").to_string(),
                platform: i["platform"].as_str().map(String::from),
                size: i["size"].as_str().unwrap_or("").to_string(),
                appearance: match i["appearances"].as_array().map(Vec::as_slice) {
                    None | Some([]) => Some(0),
                    Some([a]) => match (a["appearance"].as_str(), a["value"].as_str()) {
                        (Some("luminosity"), Some("dark")) => Some(1),
                        (Some("luminosity"), Some("tinted")) => Some(TINTED),
                        _ => None,
                    },
                    Some(_) => None,
                },
            })
        })
        .collect())
}

/// The appearance value of an app icon's tinted image.
const TINTED: u16 = 10;

enum IconSource {
    /// A single universal 1024 px image (its file name), scaled for each
    /// size, and its dark and tinted images (appearance, file name, image).
    Single(String, image::Rgba, Vec<(u16, String, image::Rgba)>),
    /// An image per size.
    PerSize(Vec<iconset::Slot>),
}

/// An app icon set's images; None for a set with no images, which compiles
/// to nothing. Building for iOS, Xcode ignores a set's macOS images (and
/// compiles a set of only those to nothing).
fn app_icon_set(icon_dir: &Path, ios: bool) -> Result<Option<IconSource>, String> {
    let images = icon_images(icon_dir)?;
    if images.is_empty() || (ios && images.iter().all(|i| i.idiom == "mac")) {
        return Ok(None);
    }
    let universal: Vec<&IconImage> = images.iter().filter(|i| i.idiom == "universal" && i.platform.as_deref() == Some("ios") && i.size == "1024x1024").collect();
    let others = images.iter().filter(|i| !(ios && i.idiom == "mac")).count();
    let any: Vec<&&IconImage> = universal.iter().filter(|i| i.appearance == Some(0)).collect();
    if any.len() != 1 || others != universal.len() || universal.iter().any(|i| i.appearance.is_none()) {
        let contents = read_json(&icon_dir.join("Contents.json"))?;
        let slots = iconset::slots(icon_dir, &contents["images"]).map_err(|e| format!("{}/{e}", icon_dir.display()))?;
        return Ok(Some(IconSource::PerSize(slots)));
    }
    let read = |icon: &IconImage| -> Result<image::Rgba, String> {
        let bytes = std::fs::read(&icon.file).map_err(|e| format!("{}: {e}", icon.file.display()))?;
        let src = image::decode_png_srgb(&bytes).map_err(|e| format!("{}: {e}", icon.file.display()))?;
        if src.width != 1024 || src.height != 1024 {
            return Err(format!("{}: is {}x{} but should be 1024x1024", icon.file.display(), src.width, src.height));
        }
        Ok(src)
    };
    let icon = any[0];
    let src = read(icon)?;
    let mut variants = Vec::new();
    for i in universal.iter().filter(|i| i.appearance != Some(0)) {
        let appearance = i.appearance.expect("checked above");
        if variants.iter().any(|v: &(u16, String, image::Rgba)| v.0 == appearance) {
            return Err(format!("{}: two app icon images for one appearance", icon_dir.display()));
        }
        variants.push((appearance, i.filename.clone(), read(i)?));
    }
    Ok(Some(IconSource::Single(icon.filename.clone(), src, variants)))
}

fn write_partial_info_plist(o: &Options, mut entries: Vec<(&str, Value)>, outputs: &mut Vec<PathBuf>) -> Result<(), String> {
    let launch = o.launch_entries.borrow();
    if !launch.is_empty() {
        entries.push(("UILaunchImages", Value::Array(launch.clone())));
    }
    if let Some(name) = o.sticker_icon.borrow().as_ref() {
        entries.push(("MSMessagesExtensionStoreIconName", Value::string(name.clone())));
    }
    if let Some(p) = &o.partial_info_plist {
        std::fs::write(p, cf::xml::to_bytes(&Value::dict(entries))).map_err(|e| e.to_string())?;
        outputs.push(p.clone());
    }
    Ok(())
}

/// `compile` of each set on its own: what it gives of those it compiles, and
/// why it refuses the others.
fn each<T>(sets: &[(String, PathBuf)], refused: &mut Vec<String>, compile: impl Fn(&[(String, PathBuf)]) -> Result<T, String>) -> Vec<T> {
    sets.chunks(1).filter_map(|set| compile(set).map_err(|e| refused.push(e)).ok()).collect()
}

/// Xcode's own flattened images, pre-rendered beside the document
/// (tools/icon_flattened.py), which make the output Xcode's; without them the
/// rasters are this actool's own renderings, where those are accepted.
fn flattened_images(o: &Options, doc: &Path) -> Result<Option<flattened::Flattened>, String> {
    let flat = flattened::read(doc)?;
    if flat.is_none() && !o.relax_icon_composer {
        return Err(format!("{}: Icon Composer documents' flattened images are Xcode's only when pre-rendered beside the document (tools/icon_flattened.py, on a Mac with Xcode, writes its Flattened folder); else this actool's own renderings, which --config=relax_actool_icon_composer accepts (docs/clean-room/actool.md)", doc.display()));
    }
    Ok(flat)
}

/// Why the app icon is refused, as far as reading it tells: beside other
/// assets that are, so that all are listed at once.
fn icon_refusal(o: &Options, platform: &str, scan: &Scan, document: Option<&PathBuf>) -> Option<String> {
    if let Some(doc) = document {
        return flattened_images(o, doc).err();
    }
    let (_, dir) = scan.icon_sets.iter().find(|(n, _)| Some(n) == o.app_icon.as_ref())?;
    app_icon_set(dir, platform == "ios").err()
}

/// Compiles the inputs, or says why it can't, a line for each asset.
fn run(o: &Options) -> Result<Vec<PathBuf>, Vec<String>> {
    let mut refused = Vec::new();
    match compile(o, &mut refused) {
        Ok(outputs) if refused.is_empty() => return Ok(outputs),
        Ok(_) => {}
        Err(e) => refused.push(e),
    }
    refused.sort();
    refused.dedup();
    Err(refused)
}

/// The files written; none of an asset is where any is `refused`.
fn compile(o: &Options, refused: &mut Vec<String>) -> Result<Vec<PathBuf>, String> {
    let out_dir = o.compile.clone().unwrap();
    if !o.alternate_icons.is_empty() && (platform_name(&o.platform)? != "ios" || o.app_icon.is_none() || o.target_devices.iter().any(|d| d == "mac")) {
        return Err("alternate app icons other than an iOS app's beside its --app-icon are not supported by this actool".into());
    }
    if !out_dir.is_dir() {
        return Err(format!("The output directory \"{}\" does not exist.", out_dir.display()));
    }
    let platform = platform_name(&o.platform)?;
    let devices: Vec<&str> = o.target_devices.iter().map(String::as_str).collect();
    let phone = devices.contains(&"iphone");
    let pad = devices.contains(&"ipad");
    let mut outputs = Vec::new();

    // An Icon Composer document is an input of its own; catalogs are the rest.
    let is_document = |p: &PathBuf| p.extension().is_some_and(|e| e == "icon");
    let catalogs: Vec<PathBuf> = o.inputs.iter().filter(|p| !is_document(p)).cloned().collect();
    let mut scan = scan(&catalogs)?;
    {
        // Every named asset the catalog compiles, for identifiers that collide.
        let mut names: Vec<String> = Vec::new();
        for list in [&scan.icon_sets, &scan.icon_families, &scan.brand_assets, &scan.solid_stacks, &scan.image_sets, &scan.color_sets, &scan.data_sets, &scan.launch_images, &scan.sticker_icons, &scan.symbol_sets, &scan.texture_sets] {
            names.extend(list.iter().map(|(n, _)| n.clone()));
        }
        for atlas in &scan.atlases {
            names.push(atlas.name.clone());
            names.extend(atlas.members.iter().map(|(n, _)| n.clone()));
        }
        assign_identifiers(&names);
    }
    // An asset refused doesn't keep the others from being looked at.
    refused.append(&mut scan.refused);
    let stacked = scan.image_stacks.iter().map(|d| (d, "image stack")).chain(scan.solid_stacks.iter().map(|(_, d)| (d, "visionOS App Icon")));
    refused.extend(stacked.filter_map(|(dir, kind)| stack_layers(dir, kind).err()));
    one_image_set_per_name(&catalogs, &mut scan.image_sets, &mut o.warnings.borrow_mut(), refused)?;
    // Below 2019's systems Xcode stores each image twice, a legacy rendition
    // beside one keyed by deployment target (`legacy_images`).
    if legacy_images(platform, &o.minimum_deployment_target) {
        let image_sets = scan.image_sets.iter().map(|(_, d)| d.join("Contents.json")).filter(|c| c.is_file()).map(|c| read_json(&c)).collect::<Result<Vec<_>, _>>()?;
        let any_images = image_sets.iter().any(|c| has_entries(c, "images", "filename"))
            || o.app_icon.is_some()
            || document_inputs(o)
            || !scan.launch_images.is_empty()
            || !scan.brand_assets.is_empty()
            || !scan.solid_stacks.is_empty()
            || !scan.atlases.is_empty()
            || !scan.symbol_sets.is_empty()
            || !scan.texture_sets.is_empty();
        if any_images {
            return Err(format!("images for a deployment target before iOS 13, tvOS 13, watchOS 6 or macOS 10.15 ({}), where Xcode adds legacy renditions, are not supported by this actool", o.minimum_deployment_target));
        }
    }
    for (kind, sets) in [("colour", &scan.color_sets), ("data", &scan.data_sets)] {
        let again = sets.iter().enumerate().filter(|(i, (n, _))| sets[..*i].iter().any(|(m, _)| m == n));
        refused.extend(again.map(|(_, (name, _))| format!("{kind} sets named alike (\"{name}\") are not supported by this actool")));
    }
    // tvOS brand assets that --app-icon doesn't name are left out, and
    // visionOS solid image stacks but for visionOS, which compiles them all
    // (two probes for iOS, 250 for the five platforms).
    let named = |list: &mut Vec<(String, PathBuf)>| list.retain(|(n, _)| o.app_icon.as_deref() == Some(n.as_str()));
    named(&mut scan.brand_assets);
    if platform != "vision" {
        named(&mut scan.solid_stacks);
    }
    let document = o.inputs.iter().find(|p| is_document(p) && o.app_icon.as_deref().is_some_and(|n| p.file_stem().is_some_and(|s| s.to_string_lossy() == n)));
    if let Some(p) = o.inputs.iter().find(|p| is_document(p) && Some(*p) != document) {
        return Err(format!("{}: only the app icon's own Icon Composer document is supported by this actool", p.display()));
    }
    let mac = platform == "macosx";
    // A macOS Icon Composer document's smallest flattened images take the
    // first atlas at 2x.
    let reserved: &[(u32, usize)] = if mac && document.is_some() { &[(2, 1)] } else { &[] };
    let (mut symbol_facets, mut glyphs, mut symbols) = (Vec::new(), Vec::new(), Vec::new());
    for (facets, own, bitmaps) in each(&scan.symbol_sets, refused, |s| symbol::compile(s, platform, o.relax_vector, name_identifier)) {
        symbol_facets.extend(facets);
        glyphs.extend(own);
        symbols.extend(bitmaps);
    }
    let (packed_data, data): (Vec<_>, Vec<_>) = each(&scan.data_sets, refused, |s| Ok((dataset::images(s, name_identifier)?, dataset::compile(s, name_identifier)?))).into_iter().unzip();
    let packed_data = packed_data.concat();
    let textures = each(&scan.texture_sets, refused, |s| texture::compile(s, platform, o.relax_texture, name_identifier));
    let mut atlases = Vec::new();
    for atlas in &scan.atlases {
        match imageset::compile_atlases(std::slice::from_ref(atlas), phone && pad, platform, name_identifier, refused) {
            Ok(atlas) => atlases.push(atlas),
            Err(e) => refused.push(e),
        }
    }
    let colors = each(&scan.color_sets, refused, |s| colorset::compile(s, phone && pad, platform, name_identifier));
    let images = imageset::compile_all(&scan.image_sets, phone && pad, platform, reserved, o.relax_vector, name_identifier, Vec::new(), symbols.clone(), packed_data.clone(), refused);
    let family = icon_family(o, platform, &mut scan, refused).unwrap_or_else(|e| {
        refused.push(e);
        None
    });
    let stacks = stacks(o, platform, &scan, refused);
    // Building for iOS or watchOS without --include-all-app-icons (refused),
    // Xcode ignores the icon sets --app-icon doesn't name, as if they weren't
    // there, and all of them without it (three probes, and two for watchOS).
    if !matches!(platform, "ios" | "watch" | "macosx") && !(platform == "vision" && !scan.solid_stacks.is_empty()) {
        for (_, dir) in scan.icon_sets.iter().filter(|(name, _)| o.app_icon.as_ref() != Some(name)) {
            match icon_images(dir) {
                Ok(images) if images.is_empty() => {}
                Ok(_) => refused.push(format!("{}: app icon sets other than --app-icon's are not supported by this actool yet", dir.display())),
                Err(e) => refused.push(e),
            }
        }
    }
    if !refused.is_empty() {
        refused.extend(images.err());
        refused.extend(stacks.err());
        refused.extend(icon_refusal(o, platform, &scan, document));
        return Ok(Vec::new());
    }
    let (mut images, stacks) = (images?, stacks?);
    // The launch image set --launch-image names is copied into the bundle;
    // the others compile to nothing.
    if let Some(name) = &o.launch_image {
        let (_, dir) = scan.launch_images.iter().find(|(n, _)| n == name).ok_or_else(|| format!("none of the input catalogs contains a launch image set named \"{name}\""))?;
        if platform != "ios" {
            return Err("launch images are supported by this actool for iOS only".into());
        }
        let compiled = launchimage::compile(name, dir, phone, pad)?;
        for (file, source) in &compiled.files {
            let p = out_dir.join(file);
            std::fs::copy(source, &p).map_err(|e| format!("{}: {e}", source.display()))?;
            outputs.push(p);
        }
        if let Some((file, bytes)) = &compiled.made {
            let p = out_dir.join(file);
            std::fs::write(&p, bytes).map_err(|e| format!("{}: {e}", p.display()))?;
            outputs.push(p);
        }
        *o.launch_entries.borrow_mut() = compiled.entries;
    }
    // An app icon set of an image per size whose atlases would share a scale
    // and idiom with image sets' packed images: its icons pack with theirs.
    let deferred_icons = per_size_deferral(o, platform, &scan, family.as_ref(), document.is_some(), phone, pad, &images)?;
    if let Some((name, slots, defer)) = &deferred_icons {
        let watch = o.target_devices.iter().any(|d| d == "watch");
        let mac = o.target_devices.iter().any(|d| d == "mac");
        let icons = iconset::compile_deferring(name, name_identifier(name), slots, phone, pad, watch, mac, defer)?.deferred;
        images = imageset::compile_all(&scan.image_sets, phone && pad, platform, reserved, o.relax_vector, name_identifier, icons, symbols, packed_data, refused)?;
        if !refused.is_empty() {
            return Ok(Vec::new());
        }
    }
    let defer: Vec<iconset::Group> = deferred_icons.map(|d| d.2).unwrap_or_default();
    // A sticker icon set compiles only when --app-icon names it (two
    // probes), for iOS; its name goes in the partial Info.plist.
    if let Some((name, dir)) = scan.sticker_icons.iter().find(|(n, _)| o.app_icon.as_deref() == Some(n.as_str())) {
        if scan.icon_sets.iter().any(|(n, _)| n == name) {
            return Err(format!("{name}: both a sticker icon set and an app icon set; this actool compiles one"));
        }
        let major = o.minimum_deployment_target.split('.').next().and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
        if platform != "ios" || major < 14 {
            return Err(format!("{}: sticker icons below iOS 14, where Xcode keeps more of them, are not supported by this actool", dir.display()));
        }
        if let Some(sticker) = imageset::sticker_icon(name, dir, name_identifier(name))? {
            images.facets.extend(sticker.facets);
            images.renditions.extend(sticker.renditions);
            *o.sticker_icon.borrow_mut() = Some(name.clone());
        }
    }
    images.facets.extend(symbol_facets);
    images.renditions.extend(glyphs);
    let atlases = atlases.into_iter().map(|a| (a.facets, a.renditions));
    for (facets, renditions) in textures.into_iter().chain(atlases).chain(colors).chain(data) {
        images.facets.extend(facets);
        images.renditions.extend(renditions);
    }

    // A catalog whose only images are 3x ones, left out: Xcode writes an
    // empty Assets.car of a key format of its own for watchOS, tvOS and
    // visionOS (three probes), nothing for macOS.
    if images.is_empty() && images.dropped_3x && ["watch", "atv", "vision"].contains(&platform) {
        return Err("a catalog whose only images are 3x ones is not supported by this actool for watchOS, tvOS or visionOS".into());
    }
    if !images.is_empty() && !["ios", "macosx", "watch", "atv", "vision"].contains(&platform) {
        return Err("image, colour and data sets are supported by this actool for iOS only".into());
    }
    if let Some(name) = stacks.before(&mut images) {
        return finish(o, &out_dir, platform, Some(&name), false, Vec::new(), images, Kind::Stack, outputs);
    }
    let icon = match (&o.app_icon, document) {
        (Some(name), Some(doc)) => {
            if scan.icon_sets.iter().any(|(n, _)| n == name) {
                return Err(format!("{name}: both an Icon Composer document and an app icon set; this actool compiles one"));
            }
            let flat = flattened_images(o, doc)?;
            return document_icon(o, &out_dir, platform, name, doc, outputs, images, flat.as_ref());
        }
        (Some(name), None) if scan.sticker_icons.iter().any(|(n, _)| n == name) => None,
        (Some(name), None) => {
            let (_, dir) = scan.icon_sets.iter().find(|(n, _)| n == name).ok_or_else(|| format!("none of the input catalogs contains an app icon set named \"{name}\""))?;
            // An icon set whose images are all for other platforms is an error,
            // as Xcode has it (a macOS icon set for iOS); one without images
            // compiles to nothing (the SwiftUI template's).
            match app_icon_set(dir, platform == "ios")? {
                Some(source) => Some((name.clone(), source)),
                None if !icon_images(dir)?.is_empty() => {
                    return Err(format!("The stickers icon set, app icon set, or icon stack named \"{name}\" did not have any applicable content."));
                }
                None => None,
            }
        }
        (None, _) => family.map(|(name, slots)| (name, IconSource::PerSize(slots))),
    };
    let Some((icon_name, source)) = icon else {
        if !images.is_empty() {
            let kind = if platform == "macosx" { Kind::Mac } else { Kind::Ios { phone: None, pad: None } };
            return finish(o, &out_dir, platform, None, false, Vec::new(), images, kind, outputs);
        }
        // Nothing to compile: no Assets.car, an empty partial Info.plist.
        write_partial_info_plist(o, Vec::new(), &mut outputs)?;
        return Ok(outputs);
    };
    let (filename, src, variants) = match source {
        IconSource::Single(filename, src, variants) => (filename, src, variants),
        IconSource::PerSize(_) if !o.alternate_icons.is_empty() => {
            return Err("alternate app icons beside a primary icon of several sizes are not supported by this actool".into());
        }
        IconSource::PerSize(slots) => return per_size_icon(o, &out_dir, platform, &icon_name, &slots, phone, pad, outputs, images, &defer),
    };

    let bgra = src.to_bgra();
    // CgBI for a device build with --compress-pngs (as rules_apple passes);
    // otherwise the PNG a simulator build gets.
    let cgbi = !o.platform.ends_with("simulator") && o.compress_pngs;
    let bundle_png = |size: usize| -> Result<Vec<u8>, String> {
        let resized = image::resize(&bgra, size, size);
        if cgbi {
            return Ok(image::cgbi_png(&resized));
        }
        let rgba = resized.opaque_rgba().ok_or("a translucent app icon is not supported by this actool for simulators")?;
        Ok(image::plain_png(&rgba, true))
    };

    // The bundle's flat icons, 60pt@2x for iPhone and 76pt@2x for iPad,
    // both whatever the target devices; each device's entry lists them as
    // for both and names the icon only for a target.
    for (file, size) in [(format!("{icon_name}60x60@2x.png"), 120), (format!("{icon_name}76x76@2x~ipad.png"), 152)] {
        let p = out_dir.join(file);
        std::fs::write(&p, bundle_png(size)?).map_err(|e| e.to_string())?;
        outputs.push(p);
    }
    let phone_icons = iconset::DeviceIcons { files: vec![format!("{icon_name}60x60")], named: phone };
    let pad_icons = iconset::DeviceIcons { files: vec![format!("{icon_name}60x60"), format!("{icon_name}76x76")], named: pad };

    let mut renditions = single_icon_renditions(&icon_name, &filename, &src, &variants, phone, pad);
    if renditions.is_empty() {
        return Err("--target-device iphone and/or ipad is required".into());
    }
    // Alternate icons are compiled as the primary is, but for the bundle's
    // flat icons, and named in the partial Info.plist (two probes).
    for alternate in &o.alternate_icons {
        let (_, dir) = scan.icon_sets.iter().find(|(n, _)| n == alternate).ok_or_else(|| format!("none of the input catalogs contains an app icon set named \"{alternate}\""))?;
        let Some(IconSource::Single(file, image, variants)) = app_icon_set(dir, true)? else {
            return Err(format!("{}: an alternate app icon other than a single-size one is not supported by this actool", dir.display()));
        };
        renditions.extend(single_icon_renditions(alternate, &file, &image, &variants, phone, pad));
        images.facets.push(car::Facet {
            name: alternate.clone(),
            attrs: vec![(car::ATTR_ELEMENT, car::ELEMENT_ICON), (car::ATTR_PART, car::PART_ICON_IMAGE), (car::ATTR_IDENTIFIER, name_identifier(alternate))],
        });
    }
    finish(o, &out_dir, platform, Some(&icon_name), false, renditions, images, Kind::Ios { phone: Some(phone_icons), pad: Some(pad_icons) }, outputs)
}

/// A single-size iOS app icon's renditions: per target idiom, the 1024 px
/// image, the index of its sizes and its dark and tinted images.
#[allow(clippy::too_many_arguments)]
fn single_icon_renditions(icon_name: &str, filename: &str, src: &image::Rgba, variants: &[(u16, String, image::Rgba)], phone: bool, pad: bool) -> Vec<car::Rendition> {
    let bgra = src.to_bgra();
    // Assets.car: per idiom, the 1024 px image and the index of its sizes.
    let id = name_identifier(icon_name);
    // A grey image is stored as GA8, as its dark and tinted ones are (two
    // probes); its bundle PNGs are RGBA as any other's.
    // Its MLEC version says whether it is opaque (15 icons).
    let versions = car::MlecVersions::opacity(src.data.chunks_exact(4).all(|p| p[3] == 255));
    let image_csi = if src.is_gray() {
        let ga: Vec<u8> = src.premultiplied_bgra().chunks_exact(4).flat_map(|p| [p[0], p[3]]).collect();
        car::icon_image_gray_csi(filename, 1024, 1024, 1, &ga, versions)
    } else {
        car::icon_image_csi(filename, 1024, 1024, 1, &bgra.data, versions)
    };
    let multi_csi = car::multisized_csi(icon_name, &[(1024, 1024, 1)]);
    let rendition = |idiom: u16, part: u16, dim2: u16, csi: &Vec<u8>| car::Rendition {
        attrs: vec![(car::ATTR_SCALE, 1), (car::ATTR_IDIOM, idiom), (car::ATTR_DIMENSION2, dim2), (car::ATTR_IDENTIFIER, id), (car::ATTR_ELEMENT, car::ELEMENT_ICON), (car::ATTR_PART, part)],
        csi: csi.clone(),
    };
    let multi = |idiom| rendition(idiom, car::PART_MULTISIZED_IMAGE, 0, &multi_csi);
    let img = |idiom| rendition(idiom, car::PART_ICON_IMAGE, 1, &image_csi);
    // Dark and tinted images are the 1024 px image's for their appearance,
    // a grey one stored as GA8 (as image sets' are).
    let variant_csis: Vec<(u16, Vec<u8>)> = variants
        .iter()
        .map(|(appearance, file, image)| {
            // Their MLEC versions say whether they are opaque, as other iOS
            // icons' do (a translucent dark image, Chromium's).
            let versions = car::MlecVersions::opacity(image.data.chunks_exact(4).all(|p| p[3] == 255));
            let csi = if image.is_gray() {
                let ga: Vec<u8> = image.premultiplied_bgra().chunks_exact(4).flat_map(|p| [p[0], p[3]]).collect();
                car::icon_image_gray_csi(file, 1024, 1024, 1, &ga, versions)
            } else {
                car::icon_image_csi(file, 1024, 1024, 1, &image.to_bgra().data, versions)
            };
            (*appearance, csi)
        })
        .collect();
    let mut renditions = Vec::new();
    for (wanted, idiom) in [(phone, car::IDIOM_PHONE), (pad, car::IDIOM_PAD)] {
        if wanted {
            renditions.push(img(idiom));
            renditions.push(multi(idiom));
            for (appearance, csi) in &variant_csis {
                let mut r = rendition(idiom, car::PART_ICON_IMAGE, 1, csi);
                r.attrs.push((car::ATTR_APPEARANCE, *appearance));
                renditions.push(r);
            }
        }
    }
    renditions
}

/// The icon family (an `.iconset` folder) a catalog for macOS holds, and its
/// images: compiled as `--app-icon`'s icon set of the same images, but for
/// the bundle's .icns and the partial Info.plist. Xcode ignores them for iOS,
/// tvOS and watchOS (a probe each).
fn icon_family(o: &Options, platform: &str, scan: &mut Scan, refused: &mut Vec<String>) -> Result<Option<(String, Vec<iconset::Slot>)>, String> {
    let families = std::mem::take(&mut scan.icon_families);
    let Some((name, dir)) = families.first().filter(|_| !matches!(platform, "ios" | "atv" | "watch")) else { return Ok(None) };
    if platform != "macosx" || o.app_icon.is_some() || families.len() > 1 {
        refused.extend(families.iter().map(|(_, dir)| format!("{}: an icon family for {platform}, beside another or an app icon, is not supported by this actool", dir.display())));
        return Ok(None);
    }
    let mut slots = Vec::new();
    for size in [16, 32, 128, 256, 512] {
        for scale in [1, 2] {
            let filename = format!("icon_{size}x{size}{}.png", if scale == 2 { "@2x" } else { "" });
            slots.push(iconset::Slot { idiom: "mac", subtype: 0, size: size as f64, scale, file: dir.join(&filename), filename, image: None, universal: false });
        }
    }
    let mut named: Vec<&str> = slots.iter().map(|s| s.filename.as_str()).collect();
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut found: Vec<String> = entries.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| !n.starts_with('.') && n != "Contents.json").collect();
    named.sort();
    found.sort();
    if named != found {
        return Err(format!("{}: an icon family of other files than its ten images is not supported by this actool", dir.display()));
    }
    Ok(Some((name.clone(), slots)))
}

/// Whether an image stack is one of brand assets'.
fn in_brand_assets(dir: &Path) -> bool {
    dir.parent().is_some_and(|p| p.extension().is_some_and(|e| e == "brandassets"))
}

/// A tvOS image stack and its renditions, at 1x or at 1x and 2x: `size`
/// points, or as large as its back layer.
fn tv_stack(dir: &Path, size: Option<(usize, usize)>) -> Result<(stack::Stack, Vec<car::Rendition>), String> {
    let mut scales = stack::scales(dir)?;
    scales.sort();
    let (stacks, scales): (Vec<stack::Stack>, &[u32]) = match scales.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["1x", "2x"] => (stack::read(dir, "imagestacklayer", "tv", ["1x", "2x"])?.into(), &[1, 2]),
        ["1x"] => (stack::read(dir, "imagestacklayer", "tv", ["1x"])?.into(), &[1]),
        _ => return Err(format!("{}: an image stack without images at 1x, or at 1x and 2x, is not supported by this actool", dir.display())),
    };
    let back = &stacks[0].layers.last().expect("a stack has two layers").image;
    let (w, h) = size.unwrap_or((back.width, back.height));
    let renditions = stack::tv(&stacks, scales, w, h)?;
    Ok((stacks.into_iter().next().expect("a scale"), renditions))
}

/// Refuses the asset at `dir`, unless it is already.
fn refuse_once(refused: &mut Vec<String>, dir: &Path, reason: String) {
    let dir = dir.display().to_string();
    if !refused.iter().any(|r| r.starts_with(&dir)) {
        refused.push(reason);
    }
}

/// Image stacks' facets and renditions, and the name of --app-icon's.
#[derive(Default)]
struct Stacks {
    icon: Option<String>,
    facets: Vec<car::Facet>,
    renditions: Vec<car::Rendition>,
}

impl Stacks {
    /// Put before `images`' own; the name of --app-icon's.
    fn before(mut self, images: &mut imageset::Compiled) -> Option<String> {
        self.facets.append(&mut images.facets);
        self.renditions.append(&mut images.renditions);
        (images.facets, images.renditions) = (self.facets, self.renditions);
        self.icon
    }
}

/// tvOS's and visionOS's image stacks. Xcode compiles
/// brand assets only as --app-icon's, and every solid image stack whether
/// or not it is; what stands beside a stack compiles as without it (528
/// probes). Those for another platform are refused.
fn stacks(o: &Options, platform: &str, scan: &Scan, refused: &mut Vec<String>) -> Result<Stacks, String> {
    let devices = |d: &str| o.target_devices.len() == 1 && o.target_devices[0] == d;
    let named = |name: &str| o.app_icon.as_deref() == Some(name);
    let (mut compiled, before) = (Vec::new(), refused.len());
    if let Some((_, dir)) = scan.brand_assets.first() {
        if platform != "atv" || !devices("tv") {
            return Err(format!("{}: brand assets are supported by this actool for tvOS, --target-device tv", dir.display()));
        }
    }
    for (_, dir) in scan.brand_assets.iter().filter(|(n, _)| named(n)) {
        let contents = read_json(&dir.join("Contents.json"))?;
        let assets = contents["assets"].as_array().cloned().unwrap_or_default();
        let [asset] = &assets[..] else {
            return Err(format!("{}: brand assets other than one primary app icon are not supported by this actool", dir.display()));
        };
        let file = asset["filename"].as_str().unwrap_or("");
        if asset["role"].as_str() != Some("primary-app-icon") || asset["idiom"].as_str() != Some("tv") || !file.ends_with(".imagestack") {
            return Err(format!("{}: brand assets other than one primary app icon are not supported by this actool", dir.display()));
        }
        let size = asset["size"].as_str().unwrap_or("");
        let (w, h) = size.split_once('x').and_then(|(w, h)| Some((w.parse::<usize>().ok()?, h.parse::<usize>().ok()?))).ok_or_else(|| format!("{}: size {size:?}", dir.display()))?;
        let dir = dir.join(file);
        match tv_stack(&dir, Some((w, h))) {
            Ok(stack) => compiled.push(stack),
            Err(e) => refuse_once(refused, &dir, e),
        }
    }
    let icon = compiled.first().map(|(s, _): &(stack::Stack, _)| s.name.clone());
    // tvOS's image stacks outside brand assets compile whether or not
    // --app-icon names them, the size of their back layer.
    for dir in scan.image_stacks.iter().filter(|d| !in_brand_assets(d)) {
        // (They compile to nothing for iOS and macOS, a probe each.)
        if matches!(platform, "ios" | "macosx") {
            continue;
        }
        if platform != "atv" || !devices("tv") {
            refuse_once(refused, dir, format!("{}: image stacks are supported by this actool for tvOS, --target-device tv", dir.display()));
            continue;
        }
        match tv_stack(dir, None) {
            Ok(stack) => compiled.push(stack),
            Err(e) => refuse_once(refused, dir, e),
        }
    }
    for (_, dir) in &scan.solid_stacks {
        if platform != "vision" || !devices("vision") {
            refuse_once(refused, dir, format!("{}: solid image stacks are supported by this actool for visionOS, --target-device vision", dir.display()));
            continue;
        }
        match stack::read(dir, "solidimagestacklayer", "reality", ["2x"]).and_then(|[stack]| Ok((stack::vision(&stack)?, stack))) {
            Ok((renditions, stack)) => compiled.push((stack, renditions)),
            Err(e) => refuse_once(refused, dir, e),
        }
    }
    if compiled.is_empty() || refused.len() > before {
        return Ok(Stacks::default());
    }
    if platform == "atv" && !scan.icon_sets.is_empty() {
        return Err("app icon sets alongside an image stack app icon are not supported by this actool".into());
    }
    // Brand assets' icon goes by its image stack's name.
    if let Some((stack, _)) = compiled.iter().find(|(s, _)| platform == "atv" && icon.is_none() && named(&s.name)) {
        return Err(format!("{}: --app-icon names an image stack, not brand assets", stack.name));
    }
    let icon = icon.or_else(|| compiled.iter().map(|(s, _)| s.name.clone()).find(|n| named(n)));
    let (mut facets, mut renditions) = (Vec::new(), Vec::new());
    for (stack, own) in compiled {
        facets.push(car::Facet { name: stack.name.clone(), attrs: vec![(car::ATTR_ELEMENT, car::ELEMENT_ICON), (car::ATTR_PART, car::PART_STACK), (car::ATTR_IDENTIFIER, name_identifier(&stack.name))] });
        for l in &stack.layers {
            let lid = name_identifier(&l.facet);
            let attrs = if platform == "atv" {
                vec![(car::ATTR_ELEMENT, car::ELEMENT_ICON), (car::ATTR_PART, car::PART_STACK), (car::ATTR_IDENTIFIER, lid)]
            } else {
                vec![(car::ATTR_ELEMENT, car::ELEMENT_TEXTURE), (car::ATTR_PART, car::PART_STACK), (car::ATTR_IDENTIFIER, lid), (car::ATTR_IDIOM, car::IDIOM_VISION)]
            };
            facets.push(car::Facet { name: l.facet.clone(), attrs });
        }
        renditions.extend(own);
    }
    Ok(Stacks { icon, facets, renditions })
}

/// macOS's appearances by number, as image and colour sets
/// (colorset::MAC_APPEARANCE_VALUES) and Icon Composer documents use them.
const MAC_APPEARANCES: [(&str, u16); 7] = [
    ("NSAppearanceNameSystem", 0),
    ("NSAppearanceNameDarkAqua", 1),
    ("NSAppearanceNameAccessibilitySystem", 3),
    ("NSAppearanceNameAccessibilityDarkAqua", 6),
    ("NSAppearanceNameAqua", 8),
    ("NSAppearanceNameAccessibilityAqua", 9),
    ("ISAppearanceTintable", TINTED),
];

/// A macOS catalog's table of appearances: none when no rendition has one,
/// otherwise those used, System only when an image or colour has no
/// appearance (data never has one; two of the holdout's catalogs), by name.
fn mac_appearances(renditions: &[car::Rendition]) -> Vec<(String, u16)> {
    let used: Vec<u16> = renditions.iter().filter(|r| !r.is_data_set()).map(|r| r.attrs.iter().find(|a| a.0 == car::ATTR_APPEARANCE).map_or(0, |a| a.1)).collect();
    if used.iter().all(|&v| v == 0) {
        return Vec::new();
    }
    let mut table: Vec<(String, u16)> = MAC_APPEARANCES.iter().filter(|(_, v)| used.contains(v)).map(|(n, v)| (n.to_string(), *v)).collect();
    table.sort();
    table
}

/// The catalog's table of appearances: those its images, colours and icons
/// use, Any only when one has no appearance (a dark image alone gives Dark
/// alone; data and textures never count), by name.
fn appearances(renditions: &[car::Rendition]) -> Vec<(String, u16)> {
    let mut values = Vec::new();
    for r in renditions.iter().filter(|r| !r.is_data_set() && !r.is_texture_set()) {
        let v = r.attrs.iter().find(|a| a.0 == car::ATTR_APPEARANCE).map_or(0, |a| a.1);
        if !values.contains(&v) {
            values.push(v);
        }
    }
    let name = |v: u16| if v == TINTED { "ISAppearanceTintable".to_string() } else { colorset::APPEARANCES[v as usize].to_string() };
    let mut table: Vec<(String, u16)> = values.into_iter().map(|v| (name(v), v)).collect();
    table.sort();
    table
}

/// What an app icon's catalog and partial Info.plist are for.
enum Kind {
    Ios { phone: Option<iconset::DeviceIcons>, pad: Option<iconset::DeviceIcons> },
    Watch,
    Mac,
    /// An Icon Composer document's: a macOS catalog with an appearance table.
    MacLayered,
    /// tvOS's or visionOS's layered one, its facets among the images'.
    Stack,
}

/// Writes Assets.car and the partial Info.plist of an app icon.
#[allow(clippy::too_many_arguments)]
fn finish(o: &Options, out_dir: &Path, platform: &str, icon_name: Option<&str>, has_dimension1: bool, mut renditions: Vec<car::Rendition>, images: imageset::Compiled, kind: Kind, mut outputs: Vec<PathBuf>) -> Result<Vec<PathBuf>, String> {
    renditions.extend(images.renditions);

    let has_dimension2 = renditions.iter().any(|r| r.attrs.iter().any(|a| a.0 == car::ATTR_DIMENSION2));
    let has_dimension1 = has_dimension1 || renditions.iter().any(|r| r.attrs.iter().any(|a| a.0 == car::ATTR_DIMENSION1 && a.1 != 0));
    // A wide-gamut image's 16-bit rendition brings the gamut attribute, after
    // dimension 1 (iOS; macOS catalogs aren't established).
    let has_gamut = renditions.iter().any(|r| r.attrs.iter().any(|a| a.0 == car::ATTR_GAMUT));
    // An image set's images by language direction bring theirs.
    let has_direction = renditions.iter().any(|r| r.attrs.iter().any(|a| a.0 == car::ATTR_DIRECTION));
    let mac = matches!(kind, Kind::Mac | Kind::MacLayered);
    if has_gamut && mac {
        return Err("a 16-bit rendition of an image with colours outside sRGB in a macOS catalog is not supported by this actool".into());
    }
    // Symbols bring their deployment, weight and size attributes (probes
    // of iOS's and macOS's), beside an atlas's dimension1 and a gamut too
    // (270 random catalogs, 29 of them with a 16-bit rendition).
    let has_symbols = renditions.iter().any(|r| r.attrs.iter().any(|a| a.0 == car::ATTR_DEPLOYMENT));
    // iOS textures' GPU families follow dimension2 (probes); beside an
    // atlas's dimension1, a gamut or symbols their order isn't established.
    let has_graphics = renditions.iter().any(|r| r.attrs.iter().any(|a| a.0 == car::ATTR_GRAPHICS_CLASS));
    if has_graphics && (has_dimension1 || has_gamut || has_symbols) {
        return Err("textures beside a second atlas, a 16-bit rendition or symbols are not supported by this actool".into());
    }
    let key_format = if mac {
        // dimension1 and dimension2 only when something uses them, as on
        // iOS (one probe and one of the holdout's catalogs).
        let mut k = vec![car::ATTR_APPEARANCE, car::ATTR_LOCALIZATION, car::ATTR_ELEMENT, car::ATTR_PART, car::ATTR_SIZE];
        if has_direction {
            k.push(car::ATTR_DIRECTION);
        }
        k.push(car::ATTR_IDENTIFIER);
        if has_dimension1 {
            k.push(car::ATTR_DIMENSION1);
        }
        if has_dimension2 || icon_name.is_some() {
            k.push(car::ATTR_DIMENSION2);
        }
        k.extend([car::ATTR_LAYER, car::ATTR_SCALE]);
        if has_symbols {
            k.extend([car::ATTR_DEPLOYMENT, car::ATTR_GLYPH_WEIGHT, car::ATTR_GLYPH_SIZE]);
        }
        k
    } else {
        let mut k = vec![car::ATTR_APPEARANCE, car::ATTR_LOCALIZATION, car::ATTR_SCALE, car::ATTR_IDIOM, car::ATTR_SUBTYPE];
        if has_symbols {
            k.extend([car::ATTR_GLYPH_WEIGHT, car::ATTR_GLYPH_SIZE]);
        }
        if has_dimension2 {
            k.push(car::ATTR_DIMENSION2);
        }
        if has_graphics {
            k.push(car::ATTR_GRAPHICS_CLASS);
        }
        if has_dimension1 {
            k.push(car::ATTR_DIMENSION1);
        }
        if has_symbols {
            k.push(car::ATTR_DEPLOYMENT);
        }
        if has_gamut {
            k.push(car::ATTR_GAMUT);
        }
        if has_direction {
            k.push(car::ATTR_DIRECTION);
        }
        k.extend([car::ATTR_IDENTIFIER, car::ATTR_ELEMENT, car::ATTR_PART]);
        k
    };
    let sticker = o.sticker_icon.borrow().as_deref().map(name_identifier);
    let catalog = car::Catalog {
        key_format,
        facets: icon_name
            .filter(|_| !matches!(kind, Kind::Stack))
            .map(|n| car::Facet { name: n.to_string(), attrs: vec![(car::ATTR_ELEMENT, car::ELEMENT_ICON), (car::ATTR_PART, car::PART_ICON_IMAGE), (car::ATTR_IDENTIFIER, name_identifier(n))] })
            .into_iter()
            .chain(images.facets)
            .collect(),
        // A catalog of data alone, or with a sticker icon, has no
        // appearance table (one probe; an image set beside them brings one,
        // the atlas of images in data sets doesn't).
        appearances: if matches!(kind, Kind::MacLayered) {
            // An Icon Composer document's: always these four, and any other
            // its catalog's sets use (two probes).
            let mut table = mac_appearances(&renditions);
            for v in [0, 1, 8, TINTED] {
                if !table.iter().any(|t| t.1 == v) {
                    table.push((MAC_APPEARANCES.iter().find(|a| a.1 == v).unwrap().0.to_string(), v));
                }
            }
            table.sort();
            table
        } else if mac {
            // macOS: a table only when an image or colour has an appearance
            // (seven probes and the holdouts).
            mac_appearances(&renditions)
        } else if renditions.iter().all(|r| r.is_data() || r.attrs[0] == (car::ATTR_ELEMENT, car::ELEMENT_PACKED) || sticker.is_some_and(|id| r.attrs.contains(&(car::ATTR_IDENTIFIER, id)))) {
            Vec::new()
        } else {
            appearances(&renditions)
        },
        // visionOS's catalogs: schema 1 and key semantics 4, as its image
        // stacks' (one probe of each kind of set).
        schema_version: if platform == "vision" { 1 } else { 2 },
        key_semantics: if mac { 1 } else if platform == "vision" { 4 } else { 2 },
        renditions,
        xcode: xcode_identity()?,
        deployment_target: o.minimum_deployment_target.clone(),
        platform: platform.into(),
    };
    if !catalog.bitmap_key_order_established() && !crate::dmp2::storage_relaxed() {
        return Err("this catalog's number of identifiers puts its bitmap keys in an order not established for this actool".into());
    }
    let car_path = out_dir.join("Assets.car");
    std::fs::write(&car_path, catalog.to_bytes()?).map_err(|e| e.to_string())?;
    outputs.push(car_path);
    outputs.sort();

    // (An icon family is named in the catalog only.)
    let Some(icon_name) = icon_name.filter(|_| o.app_icon.is_some()) else {
        write_partial_info_plist(o, Vec::new(), &mut outputs)?;
        return Ok(outputs);
    };
    let primary = |icons: &iconset::DeviceIcons| {
        let mut entry = Vec::new();
        if !icons.files.is_empty() {
            entry.push(("CFBundleIconFiles", Value::Array(icons.files.iter().map(|f| Value::string(f.clone())).collect())));
        }
        if icons.named {
            entry.push(("CFBundleIconName", Value::string(icon_name)));
        }
        Value::dict([("CFBundlePrimaryIcon", Value::dict(entry))])
    };
    // Alternate icons by name, before the primary one, for each target
    // device (whose entry names the icon; three probes).
    let with_alternates = |entry: Value, named: bool| -> Value {
        if o.alternate_icons.is_empty() || !named {
            return entry;
        }
        let alternates = Value::dict(o.alternate_icons.iter().map(|a| (a.clone(), Value::dict([("CFBundleIconName", Value::string(a.clone()))]))));
        let Value::Dictionary(primary) = entry else { unreachable!() };
        Value::dict(std::iter::once(("CFBundleAlternateIcons".to_string(), alternates)).chain(primary))
    };
    let entries = match kind {
        Kind::Ios { phone, pad } => {
            let mut e = Vec::new();
            if let Some(icons) = &phone {
                e.push(("CFBundleIcons", with_alternates(primary(icons), icons.named)));
            }
            if let Some(icons) = &pad {
                e.push(("CFBundleIcons~ipad", with_alternates(primary(icons), icons.named)));
            }
            e
        }
        // A watch app's icons are all in the catalog.
        Kind::Watch => vec![("CFBundleIcons", Value::dict([("CFBundlePrimaryIcon", Value::dict([("CFBundleIconName", Value::string(icon_name))]))]))],
        Kind::Stack => vec![("CFBundleIcons", Value::dict([("CFBundlePrimaryIcon", Value::string(icon_name))]))],
        Kind::Mac | Kind::MacLayered => vec![("CFBundleIconFile", Value::string(icon_name)), ("CFBundleIconName", Value::string(icon_name))],
    };
    write_partial_info_plist(o, entries, &mut outputs)?;
    Ok(outputs)
}

/// An app icon set with an image per size: packed into atlases, the bundle's
/// icons copied as given (simulators and macOS only: devices' CgBI
/// conversion of them is not established).
#[allow(clippy::too_many_arguments)]
/// For `--app-icon`'s icon set of an image per size, the groups whose
/// atlases would share the image sets' packed images' scale and device:
/// there Xcode packs its icons with the image sets' images, its atlases
/// indexed after theirs (three probes, iPhone image sets beside an iPhone
/// icon set, the watch's, and 560 catalogs of macOS's). The icon set's name,
/// its slots, and those.
#[allow(clippy::type_complexity)]
fn per_size_deferral(o: &Options, platform: &str, scan: &Scan, family: Option<&(String, Vec<iconset::Slot>)>, document: bool, phone: bool, pad: bool, images: &imageset::Compiled) -> Result<Option<(String, Vec<iconset::Slot>, Vec<iconset::Group>)>, String> {
    let (name, slots) = match (o.app_icon.as_deref(), family) {
        (Some(name), _) => {
            if document || !matches!(platform, "ios" | "watch" | "macosx") {
                return Ok(None);
            }
            let Some((_, dir)) = scan.icon_sets.iter().find(|(n, _)| n == name) else { return Ok(None) };
            let Some(IconSource::PerSize(slots)) = app_icon_set(dir, platform == "ios")? else { return Ok(None) };
            (name, slots)
        }
        (None, Some((name, slots))) => (name.as_str(), slots.clone()),
        (None, None) => return Ok(None),
    };
    let watch = o.target_devices.iter().any(|d| d == "watch");
    let mac = o.target_devices.iter().any(|d| d == "mac");
    let Ok(compiled) = iconset::compile(name, name_identifier(name), &slots, phone, pad, watch, mac) else { return Ok(None) };
    let taken = |g: &iconset::Group, like: bool| images.packable.iter().any(|p| p.1 == 0 && (p.0, p.2) == (g.0, g.1) && (!like || (p.3, p.4) == (g.2, g.3)));
    let atlas = |g: &iconset::Group| compiled.packable.iter().any(|(k, n)| (k.0, k.1) == (g.0, g.1) && *n > 1);
    let mut defer: Vec<iconset::Group> = compiled
        .packable
        .iter()
        // An icon that would be stored on its own, a watch size's, a macOS
        // or iOS scale's only small one, is packed beside images as opaque and as
        // grey as it is, and stays on its own beside others (12 iOS probes).
        .filter(|(g, n)| if matches!(platform, "watch" | "macosx") { taken(g, *n == 1) } else { atlas(g) && taken(g, false) || *n == 1 && taken(g, true) })
        .map(|(g, _)| *g)
        .collect();
    defer.sort();
    defer.dedup();
    Ok((!defer.is_empty()).then(|| (name.to_string(), slots, defer)))
}

#[allow(clippy::too_many_arguments)]
fn per_size_icon(o: &Options, out_dir: &Path, platform: &str, icon_name: &str, slots: &[iconset::Slot], phone: bool, pad: bool, mut outputs: Vec<PathBuf>, images: imageset::Compiled, defer: &[iconset::Group]) -> Result<Vec<PathBuf>, String> {
    let watch = o.target_devices.iter().any(|d| d == "watch");
    let mac = o.target_devices.iter().any(|d| d == "mac");
    match (o.platform.as_str(), phone || pad, watch, mac) {
        ("iphonesimulator" | "iphoneos", true, false, false) | ("watchos" | "watchsimulator", false, true, false) | ("macosx", false, false, true) => {}
        _ => return Err(format!("this actool compiles icon sets with an image per size for iOS, watchOS and macOS, with their own target devices, not --platform {}", o.platform)),
    }
    // Its icons at `defer`'s scales and idioms were packed with the image
    // sets' images (per_size_deferral).
    let compiled = iconset::compile_deferring(icon_name, name_identifier(icon_name), slots, phone, pad, watch, mac, defer)?;
    let attr = |r: &car::Rendition, k: u16| r.attrs.iter().find(|a| a.0 == k).map_or(0, |a| a.1);
    let atlases: Vec<(u32, car::Device)> = compiled.renditions.iter().filter(|r| attr(r, car::ATTR_ELEMENT) == 9).map(|r| (attr(r, car::ATTR_SCALE) as u32, (attr(r, car::ATTR_IDIOM), attr(r, car::ATTR_SUBTYPE)))).collect();
    if images.packable.iter().any(|p| p.1 == 0 && atlases.contains(&(p.0, p.2))) {
        return Err(format!("image sets packed at a scale and idiom of the {icon_name} icon set's atlases are not supported by this actool"));
    }
    let cgbi = o.platform == "iphoneos" && o.compress_pngs;
    for (name, file) in &compiled.bundle_files {
        let p = out_dir.join(name);
        match file {
            // A device build's are converted as copypng converts a bundle's
            // PNGs, but for keeping their text.
            iconset::BundleFile::Copy(source) if cgbi => {
                let data = std::fs::read(source).map_err(|e| format!("{}: {e}", source.display()))?;
                let png = pngcrush::iphone(&data, pngcrush::Text::Kept).map_err(|e| format!("{}: {e}", source.display()))?;
                std::fs::write(&p, png).map_err(|e| format!("{}: {e}", p.display()))?
            }
            iconset::BundleFile::Copy(source) => {
                std::fs::copy(source, &p).map_err(|e| format!("{}: {e}", source.display()))?;
            }
            iconset::BundleFile::Resampled(image) if cgbi && image.opaque_rgba().is_none() => {
                return Err("a translucent app icon of all sizes is not supported by this actool for devices".into());
            }
            iconset::BundleFile::Resampled(image) => {
                let png = if cgbi { image::cgbi_png(image) } else { image::plain_png(&image.unpremultiplied_rgba(), true) };
                std::fs::write(&p, png).map_err(|e| format!("{}: {e}", p.display()))?
            }
        }
        outputs.push(p);
    }
    if let Some(icns) = compiled.icns.as_ref().filter(|_| o.app_icon.is_some()) {
        let p = out_dir.join(format!("{icon_name}.icns"));
        std::fs::write(&p, icns).map_err(|e| e.to_string())?;
        outputs.push(p);
    }
    let kind = if mac {
        Kind::Mac
    } else if watch {
        Kind::Watch
    } else {
        Kind::Ios { phone: compiled.phone, pad: compiled.pad }
    };
    finish(o, out_dir, platform, Some(icon_name), compiled.has_dimension1, compiled.renditions, images, kind, outputs)
}

/// Says that a document's images are drawn flat, without Xcode's glass: a
/// warning, or an error as `in_doubt`'s, unless whatever this actool draws
/// is accepted (`--config=relaxed`).
fn drawn_flat(o: &Options, doc: &Path, images: &str, why: &str) -> Result<(), String> {
    let what = format!("{}: the {images} may differ from Xcode's: this actool can't draw glass {why} yet, so there is none", doc.display());
    in_doubt_unless(o.relax_vector, &what)
}

/// A warning where whatever this actool draws is `accepted`, and `in_doubt`'s say otherwise.
fn in_doubt_unless(accepted: bool, what: &str) -> Result<(), String> {
    if accepted {
        threads::say(format!("warning: {what}"));
        return Ok(());
    }
    in_doubt(what)
}

/// What may differ from Xcode's in a macOS icon of an Icon Composer document that is drawn with its glass: `MAC_DOUBT` of every one, and what is known
/// of the document's colours, shadows and edges besides.
fn say_mac_doubts(o: &Options, doc: &Path, document: &icon::Document) -> Result<(), String> {
    let light = icon::Appearance::Light;
    let say = |what: &str| in_doubt_unless(o.relax_vector, &format!("{}: the macOS images may differ from Xcode's {what}", doc.display()));
    say(MAC_DOUBT)?;
    for (what, _) in document.wide_doubts(light) {
        say(what)?;
    }
    let near = document.colours_beside_a_step(light);
    if !near.is_empty() {
        say(&format!("by one or two levels in all of what is drawn in {}: another rounding of the last binary place gives the next colour", near.join(" and ")))?;
    }
    if document.negative_shadow(light) {
        say("where a shadow's opacity is less than 0, by more than a level in up to 31,114 of the largest one's 1,048,576 pixels and by up to 33 of 255 levels, and in the opacity of up to 51,233, as far as measured")?;
    }
    if document.grazes(light) {
        say("where a shape only grazes the icon's edge")?;
    }
    Ok(())
}

/// The most seen in one image of each size, of our own icons but for one whose shadow has an opacity less than 0, which has a warning of its own.
const MAC_DOUBT: &str = "along the edges of the shapes, in the shadows, in PNG layers and below glass that blurs, by more than a level in up to 11,897 pixels of the image of 1024 pixels a side, 5,752 of 512, 1,525 of 256, 2,598 of 128, 570 of 64, 214 of 32 and 13 of 16, and by up to all 255 levels as far as measured";

/// An Icon Composer document, relaxed: its layers as Xcode compiles them,
/// beside this actool's own renderings where Xcode writes its flattened
/// images (docs/clean-room/actool.md#icon-composer-documents).
#[allow(clippy::too_many_arguments)]
fn document_icon(o: &Options, out_dir: &Path, platform: &str, name: &str, doc: &Path, mut outputs: Vec<PathBuf>, images: imageset::Compiled, flat: Option<&flattened::Flattened>) -> Result<Vec<PathBuf>, String> {
    let mac = o.target_devices.iter().any(|d| d == "mac");
    let phone = o.target_devices.iter().any(|d| d == "iphone");
    let pad = o.target_devices.iter().any(|d| d == "ipad");
    let ios = platform == "ios" && (phone || pad) && !mac && o.target_devices.iter().all(|d| d == "iphone" || d == "ipad");
    if !(ios || (platform == "macosx" && mac && o.target_devices.len() == 1)) {
        return Err(format!("{}: Icon Composer documents are supported by this actool for iOS (--target-device iphone and/or ipad) and macOS (--target-device mac)", doc.display()));
    }
    if !o.alternate_icons.is_empty() {
        return Err(format!("{}: an Icon Composer document beside alternate icons is not supported by this actool", doc.display()));
    }
    let document = icon::read(doc, name, icon::Platform { mac })?;
    // The document's names share the catalog's identifiers: given out again with them (seven probes: two images of one
    // identifier, three, and an image with that of a group, a colour, or the document).
    let names: Vec<String> = document.layered()?.facets.into_iter().map(|f| f.name).chain([name.to_string()]).collect();
    assign_more_identifiers(names);
    if images.facets.iter().any(|f| f.attrs.iter().any(|a| a.0 == car::ATTR_IDENTIFIER && a.1 != name_identifier(&f.name))) {
        return Err(format!("{}: a name of the document sharing the identifier of one in a catalog is not supported by this actool", doc.display()));
    }
    let layered = document.layered()?;
    let id = name_identifier(name);
    for (file, what) in document.smaller_doubts() {
        in_doubt_unless(o.relax_vector, &format!("{}: {file}, which is larger than the icon, may be stored other than Xcode stores it {what}", doc.display()))?;
    }
    // For macOS, the document's smallest flattened images (2x, no
    // appearance, translucent colour) are packed with the catalog's images
    // of that group small enough to pack, in an atlas whose pixels can't then
    // be Xcode's (one of the holdout's catalogs).
    if mac && images.packable.contains(&(2, 0, (0, 0), false, false)) {
        return Err(format!("{}: an Icon Composer document beside translucent colour images small enough to pack at 2x is not supported by this actool for macOS", doc.display()));
    }
    let mut compiled = imageset::Compiled { facets: layered.facets, renditions: layered.renditions, ..Default::default() };
    compiled.facets.extend(images.facets);
    compiled.renditions.extend(images.renditions);
    if mac {
        // macOS: the light appearance at 16 to 512 pt @2x and 1024 pt @1x,
        // packed as an icon set's images are, and the icon family.
        // Xcode's, pre-rendered (each size drawn anew), else this actool's
        // own rendering resampled to each.
        let own = match flat {
            Some(_) => None,
            None => {
                let mut drawn = std::collections::BTreeMap::new();
                // the two of 1,024 pixels differ in the line along a dark icon's edge
                for (px, points) in [(32, 16), (64, 32), (128, 64), (256, 128), (512, 256), (1024, 512), (1024, 1024)] {
                    if let Some(image) = document.render_mac(px, points)? {
                        drawn.insert((px, points), image.to_bgra());
                    }
                }
                if drawn.len() == 7 {
                    say_mac_doubts(o, doc, &document)?;
                } else {
                    drawn_flat(o, doc, "macOS images", &format!("for {}", document.unmeasured(icon::Appearance::Light).unwrap_or("the shapes of its layers")))?;
                    let flat = document.render_mac_flat()?.to_bgra();
                    drawn = [((1024, 512), flat.clone()), ((1024, 1024), flat)].into();
                }
                Some(drawn)
            }
        };
        let at = |px: usize, points: usize| own.as_ref().map(|own| match own.get(&(px, points)) {
            Some(own) => own.unpremultiplied_rgba(),
            // the icon family's image of 16 pixels is the largest one scaled, as an icon set's is
            None => image::resize(&own[&(1024, 1024)], px, px).unpremultiplied_rgba(),
        });
        let mut slots = Vec::new();
        for (size, scale) in [(16, 2), (32, 2), (64, 2), (128, 2), (256, 2), (512, 2), (1024, 1)] {
            let filename = icon::raster_name(name, size, "NSAppearanceNameSystem");
            let image = match flat {
                Some(f) => f.get(&format!("mac/{size}@{scale}x"))?.clone(),
                None => at((size * scale) as usize, size as usize).unwrap(),
            };
            slots.push(iconset::Slot { idiom: "mac", subtype: 0, size: size as f64, scale, file: PathBuf::new(), filename, image: Some(image), universal: false });
        }
        let rasters = iconset::compile_with(name, id, &slots, false, false, false, true, false)?;
        let member = |kind: &str, px: usize| -> Result<image::Rgba, String> {
            match flat {
                Some(f) => Ok(f.get(&format!("mac/icns/{kind}"))?.clone()),
                None => Ok(at(px, px / 2).unwrap().premultiplied_round_trip()),
            }
        };
        let icns = image::icns(&[
            (b"ic13", image::plain_png(&member("ic13", 256)?, false)),
            (b"ic11", image::plain_png(&member("ic11", 32)?, false)),
            (b"ic04", image::icns_argb(&member("ic04", 16)?)),
            (b"ic07", image::plain_png(&member("ic07", 128)?, false)),
        ]);
        let p = out_dir.join(format!("{name}.icns"));
        std::fs::write(&p, icns).map_err(|e| e.to_string())?;
        outputs.push(p);
        return finish(o, out_dir, platform, Some(name), rasters.has_dimension1, rasters.renditions, compiled, Kind::MacLayered, outputs);
    }

    // iOS: per target idiom, the 1024 px image of each appearance (opaque
    // BGRA; a Tintable one grey throughout, two in grey) and the index of its sizes; the bundle's icons
    // from the default appearance's, as an icon set's.
    let mut renditions = Vec::new();
    let raster = |label: &str, appearance: icon::Appearance| -> Result<icon::GlassImage, String> {
        match flat {
            Some(f) => Ok(icon::GlassImage { image: f.get(&format!("ios/{label}"))?.clone(), grey: None }),
            // the glass rendering where the model covers the document, else the flat one
            None => match document.render_glass(appearance)? {
                Some(r) => {
                    for (what, pixels) in document.wide_doubts(appearance) {
                        in_doubt_unless(o.relax_vector, &format!("{}: the {label} image may differ from Xcode's {what}, in up to {pixels} of its 1,048,576 pixels as far as measured", doc.display()))?;
                    }
                    let near = document.colours_beside_a_step(appearance);
                    if !near.is_empty() {
                        in_doubt_unless(o.relax_vector, &format!("{}: the {label} image may differ from Xcode's by one or two levels in all of what is drawn in {}: another rounding of the last binary place gives the next colour", doc.display(), near.join(" and ")))?;
                    }
                    for what in document.edge_doubts(appearance) {
                        in_doubt_unless(o.relax_vector, &format!("{}: the {label} image may differ from Xcode's {what}", doc.display()))?;
                    }
                    for what in document.material_doubts(appearance) {
                        in_doubt_unless(o.relax_vector, &format!("{}: the {label} image may differ from Xcode's {what}", doc.display()))?;
                    }
                    if document.grazes(appearance) {
                        in_doubt_unless(o.relax_vector, &format!("{}: the {label} image may differ from Xcode's where a shape only grazes the icon's edge, in up to 95,619 of its 1,048,576 pixels as far as measured", doc.display()))?;
                    }
                    if r.grey.as_ref().is_some_and(|g| g.stored().is_none()) {
                        in_doubt_unless(o.relax_vector, &format!("{}: Xcode may store the {label} image, grey but for traces of colour, in grey", doc.display()))?;
                    }
                    Ok(r)
                }
                None => {
                    let why = document.unmeasured(appearance).unwrap_or("the shapes of its layers");
                    drawn_flat(o, doc, &format!("{label} image"), &format!("for {why}"))?;
                    Ok(icon::GlassImage { image: document.render(appearance)?, grey: None })
                }
            },
        }
    };
    let any = raster("any", icon::Appearance::Light)?.image;
    let rasters = [
        (None, "UIAppearanceAny", icon::GlassImage { image: any.clone(), grey: None }),
        (Some(icon::Appearance::Dark.value(false)), "UIAppearanceDark", raster("dark", icon::Appearance::Dark)?),
        (Some(TINTED), "ISAppearanceTintable", raster("tintable", icon::Appearance::Tinted)?),
    ];
    for (wanted, idiom) in [(phone, car::IDIOM_PHONE), (pad, car::IDIOM_PAD)] {
        if !wanted {
            continue;
        }
        renditions.push(car::Rendition {
            attrs: vec![(car::ATTR_SCALE, 1), (car::ATTR_IDIOM, idiom), (car::ATTR_IDENTIFIER, id), (car::ATTR_ELEMENT, car::ELEMENT_ICON), (car::ATTR_PART, car::PART_MULTISIZED_IMAGE)],
            csi: car::multisized_csi(name, &[(1024, 1024, 1)]),
        });
        for (appearance, appearance_name, image) in &rasters {
            let mut attrs = vec![(car::ATTR_SCALE, 1), (car::ATTR_IDIOM, idiom), (car::ATTR_DIMENSION2, 1), (car::ATTR_IDENTIFIER, id), (car::ATTR_ELEMENT, car::ELEMENT_ICON), (car::ATTR_PART, car::PART_ICON_IMAGE)];
            if let Some(a) = appearance {
                attrs.push((car::ATTR_APPEARANCE, *a));
            }
            let filename = icon::raster_name(name, 1024, appearance_name);
            let opaque = car::MlecVersions::opacity(true);
            // One grey throughout is two: grey bytes, and beside them grey halves
            if let Some(grey) = image.grey.as_ref().filter(|g| g.stored() == Some(true)) {
                let bytes: Vec<u8> = image.image.data.chunks_exact(4).flat_map(|p| [p[1], 255]).collect();
                renditions.push(car::Rendition { attrs: attrs.clone(), csi: car::icon_image_gray_csi(&filename, 1024, 1024, 1, &bytes, opaque) });
                attrs.push((car::ATTR_GAMUT, 1));
                renditions.push(car::Rendition { attrs, csi: car::icon_image_gray16_csi(&filename, 1024, 1024, 1, &grey.halves, opaque) });
                continue;
            }
            renditions.push(car::Rendition { attrs, csi: car::icon_image_csi(&filename, 1024, 1024, 1, &image.image.to_bgra().data, opaque) });
        }
    }
    let bgra = any.to_bgra();
    let cgbi = !o.platform.ends_with("simulator") && o.compress_pngs;
    for (file, label, size) in [(format!("{name}60x60@2x.png"), "60x60@2x", 120), (format!("{name}76x76@2x~ipad.png"), "76x76@2x~ipad", 152)] {
        // Xcode draws these from its 16-bit rendering: its own, pre-rendered,
        // else this actool's resampled.
        let resized = match flat {
            Some(f) => f.get(&format!("ios/{label}"))?.to_bgra(),
            None => image::resize(&bgra, size, size),
        };
        let png = if cgbi { image::cgbi_png(&resized) } else { image::plain_png(&resized.opaque_rgba().ok_or("a translucent rendering")?, true) };
        let p = out_dir.join(file);
        std::fs::write(&p, png).map_err(|e| e.to_string())?;
        outputs.push(p);
    }
    let phone_icons = iconset::DeviceIcons { files: vec![format!("{name}60x60")], named: phone };
    let pad_icons = iconset::DeviceIcons { files: vec![format!("{name}60x60"), format!("{name}76x76")], named: pad };
    finish(o, out_dir, platform, Some(name), false, renditions, compiled, Kind::Ios { phone: Some(phone_icons), pad: Some(pad_icons) }, outputs)
}


fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version") {
        print!("{}", cf::xml::to_string(&Value::dict([("com.apple.actool.version", Value::dict([
            ("bundle-version", Value::string("24303")), ("short-bundle-version", Value::string("27.0"))]))])));
        return ExitCode::SUCCESS;
    }
    let o = match parse(args.clone()) {
        Ok(o) => o,
        Err(e) => return refuse(&args, &[e]),
    };
    let compiled = run(&o);
    // Of the images xcbuild's actool draws instead there is nothing to say.
    if compiled.is_ok() || !relaxed("ACTOOL_XCBUILD") {
        threads::said().iter().for_each(|line| eprintln!("{line}"));
    }
    match compiled {
        Ok(outputs) => {
            if o.output_format == "human-readable-text" {
                let warnings = o.warnings.borrow();
                if !warnings.is_empty() {
                    println!("/* com.apple.actool.document.warnings */");
                    for w in warnings.iter() {
                        println!("{w}");
                    }
                }
                println!("/* com.apple.actool.compilation-results */");
                for p in outputs {
                    println!("{}", p.display());
                }
                println!();
            }
            ExitCode::SUCCESS
        }
        Err(e) => refuse(&args, &e),
    }
}

/// Inputs this actool can't compile as Xcode would, a reason for each: errors,
/// or xcbuild's actool when that deviation is accepted.
fn refuse(args: &[String], reasons: &[String]) -> ExitCode {
    let xcbuild = relaxed("ACTOOL_XCBUILD");
    refusal(reasons, xcbuild).iter().for_each(|line| eprintln!("{line}"));
    if !xcbuild {
        return ExitCode::FAILURE;
    }
    ExitCode::from(xcbuild_acdriver::run(args).clamp(0, 255) as u8)
}

/// What is said of refused inputs: a line for each, and their count if there
/// are several.
fn refusal(reasons: &[String], xcbuild: bool) -> Vec<String> {
    let mut lines: Vec<String> = reasons.iter().map(|r| r.replace(['\n', '\r'], " ")).collect();
    let instead = "compiling with xcbuild's actool instead";
    match (xcbuild, &mut lines[..]) {
        (true, [only]) => *only = format!("note: {only}; {instead}"),
        (true, all) => {
            all.iter_mut().for_each(|l| *l = format!("note: {l}"));
            lines.push(format!("note: {} assets refused; {instead}", reasons.len()));
        }
        (false, all) => {
            all.iter_mut().for_each(|l| *l = format!("error: {l}"));
            lines.push("note: strict mode refuses what this actool isn't known to compile as Xcode does; --config=relax_actool_xcbuild hands such input to xcbuild's actool".into());
            if reasons.len() > 1 {
                lines.push(format!("note: {} assets refused, a line above for each", reasons.len()));
            }
        }
    }
    lines
}

#[cfg(test)]
mod refusal_tests {
    use super::refusal;

    #[test]
    fn a_line_each_and_a_count() {
        let strict = "note: strict mode refuses what this actool isn't known to compile as Xcode does; --config=relax_actool_xcbuild hands such input to xcbuild's actool";
        let of = |reasons: &[&str], xcbuild| refusal(&reasons.iter().map(|r| r.to_string()).collect::<Vec<_>>(), xcbuild);
        // One is said as it always was.
        assert_eq!(of(&["a: no"], false), ["error: a: no", strict]);
        assert_eq!(of(&["a: no"], true), ["note: a: no; compiling with xcbuild's actool instead"]);
        assert_eq!(of(&["a: no", "b  c: not\nthis"], false), ["error: a: no", "error: b  c: not this", strict, "note: 2 assets refused, a line above for each"]);
        assert_eq!(of(&["a: no", "b: no"], true), ["note: a: no", "note: b: no", "note: 2 assets refused; compiling with xcbuild's actool instead"]);
    }
}

#[cfg(test)]
mod identifier_tests {
    use super::{assign_identifiers, hashed_identifier, name_identifier};

    #[test]
    fn colliding_names_get_xcodes_identifiers() {
        // Probes of 2026-12-07 (Xcode 27.2): pairs of names whose hashed
        // identifiers collide, the later in byte order replaced.
        let cases: &[(&[&str], &[(&str, u16)])] = &[
            (&["s01404", "s02060"], &[("s01404", 23454), ("s02060", 52897)]),
            (&["a", "0cWb"], &[("a", 50475)]),
            (&["Bq", "aRPuusR"], &[("Bq", 26005), ("aRPuusR", 8988)]),
            // A replacement that is taken (by 0xuKFfu's hashed identifier): one more.
            (&["nTarget", "0uulT44", "0xuKFfu"], &[("0xuKFfu", 11490), ("nTarget", 11491)]),
            // A name whose hashed identifier is an earlier name's replacement.
            (&["nTarget", "0uulT44", "zvBI"], &[("nTarget", 11490), ("zvBI", 21853)]),
            // Three alike.
            (&["09czlKu", "mTriple", "zvDFry"], &[("09czlKu", 57097), ("mTriple", 34062), ("zvDFry", 64786)]),
            (&["oCAyLR", "FAxCzY", "kWx", "eSbuV", "NjO", "Kp6Ibm"], &[("oCAyLR", 43889), ("kWx", 30378), ("NjO", 65479)]),
        ];
        for (names, want) in cases {
            let names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
            assign_identifiers(&names);
            for (name, id) in *want {
                assert_eq!(name_identifier(name), *id, "{name}");
            }
        }
        assign_identifiers(&[]);
        assert_eq!(name_identifier("s02060"), hashed_identifier("s02060"));
    }
}
