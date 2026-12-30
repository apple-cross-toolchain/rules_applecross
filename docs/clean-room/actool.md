# actool

Reproduced: `actool --compile DIR --platform iphoneos
--minimum-deployment-target V --app-icon NAME --target-device
iphone|ipad --output-partial-info-plist P CATALOG` for a catalog holding one
`.appiconset` with a single universal 1024x1024 iOS image.

Also reproduced, for every catalog in the examples except tvOS's and
visionOS's: `--platform iphonesimulator`, `watchsimulator` and `macosx`,
app icon sets with an image per size (below), iOS image sets of PNG images
(below), and catalogs that compile to nothing. visionOS's (`xrsimulator`: image stacks, below) is byte-identical
too, and so is tvOS's (`appletvsimulator`: a brand-asset image stack, whose
radiosity image is computed as Xcode computes it, below).

Outputs, all byte-identical to Xcode 27.0's for `examples/ios/CleanRoom`:
`NAME60x60@2x.png` (iPhone), `NAME76x76@2x~ipad.png` (iPad), `Assets.car`
and the partial Info.plist (`CFBundleIcons`, `CFBundleIcons~ipad`). For this
catalog Xcode's output is the same on every run, and the timestamp
`assetutil --info` prints is the file's modification time, not content.

Xcode's `Assets.car` varies from run to run when a catalog has more than one
appearance (one dark colour is enough): it writes the blocks of the
`APPEARANCEKEYS` tree, each appearance's name and id, in a random order. The
entries and every other block stay the same. This actool always writes them
in one order. Comparisons with Xcode's output allow exactly that variation
([README.md](README.md#determinism)).

## Deployment targets before 2019's systems

For a deployment target before iOS 13, tvOS 13, watchOS 6 or macOS 10.15,
Xcode stores each image twice: a legacy rendition (palette-image
compression, no deployment target in its key) beside the usual one keyed
by deployment target 2019, the key format gaining
`kCRThemeDeploymentTargetName`. Colours and data sets are unchanged (an
image set, and a colour and a data set, at each side of each threshold).
This actool refuses images there; catalogs of colours and data compile.

## Resampling

Observed: the 120 and 152 px icons are downscaled from the 1024 px image.
Step-edge and impulse images (black, grey and coloured, every amplitude
1-255) measured the filter: Lanczos-2, sampling output pixel *i* at
`c = i·(S−1)/(D−1)` with the kernel stretched by the same factor, separable,
horizontal pass first, through an 8-bit intermediate, with 14-bit
fixed-point weights.

Established through a public API: drawing the source with
`CGContextDrawImage` at `kCGInterpolationHigh` reproduces actool's pixels
exactly, while vImage's, ImageIO's thumbnails and Core Image's Lanczos do
not. Drawing impulses into a 32-bit float context then gave the weights to
nine digits: the kernel's value at every tap except the one nearest `c`,
which weighs 1; normalized over the taps; each rounded to 14 bits, and then
a tap beyond an edge added to the edge pixel's; the rounding residual of
the 14-bit weights on that nearest tap. This reproduces both icons with no
differing sample. The image is premultiplied; each resampled pixel's alpha
is then raised to its largest colour component, so that it stays
premultiplied (a translucent icon's faint edges: five random icons, every
pixel). Merging the taps beyond an edge before rounding instead
differs for noisy images near the edges (up to 12 samples, rows and
columns 1 and 118 of the 120 px icon; 25 random images through the public
API agree with rounding first).

## CgBI PNGs

A device build's bundle icons are CgBI PNGs with `--compress-pngs` (which
rules_apple always passes); without it they are the simulator's PNGs
(below), byte for byte, and Assets.car is the same either way. Observed
chunk sequence: `CgBI` (0x50002006, or 0x50002002 where a pixel isn't opaque:
15 icons), `IHDR` (8-bit RGBA),
`gAMA` 45455, `sRGB` 0, `cHRM` (sRGB primaries), `eXIf` (ColorSpace 1 and
the pixel dimensions), `iDOT`, two `IDAT`, `IEND`. Pixels are premultiplied
BGRA, every row filter 0. The two IDATs are one raw deflate stream with a
full flush between halves; searching zlib's parameters against five icons
leaves one setting: level 9, window 15, memLevel 9, `Z_FILTERED`. `iDOT`
records the halves' row counts and their IDAT offsets.

## Simulator PNGs

For `iphonesimulator` the bundle icons are plain PNGs of the same pixels:
`IHDR` (8-bit RGBA, straight alpha), `sRGB` 0, the same `eXIf`, `IDAT`
chunks of 16 KiB, `IEND`. Rows are filtered as libpng's adaptive heuristic
chooses (least sum of absolute signed values; the lower filter on a tie),
matching every row of four icons; searching zlib's parameters against them
leaves level 1, window 15, memLevel 8. When an icon set holds an image of
exactly the bundle icon's size, Xcode copies that file byte for byte (a
re-encoded source is copied as given).

## Catalogs that compile to nothing

An app icon set whose entries name no files, and a colour set with no colour
components, compile to nothing: no `Assets.car`, and an empty dictionary as
the partial Info.plist, with or without `--app-icon`
(`examples/ios/HelloWorldSwiftUI`). An image set or app icon set whose
`Contents.json` has no `images` list at all is as one with an empty list
(two probes, one of them a Flutter catalog with both).

A symbol set without a symbol (no `filename` in its `symbols`, or no
`symbols` list: Xcode's Accessory Setup Extension template has one)
compiles to nothing, beside other assets too; the catalog's `Assets.car` is
the same without it (`tests/actool_catalog` SY001). A symbol set with an SF
Symbols template is compiled as [Symbol sets](#symbol-sets) says.

A sticker pack compiles to nothing, its stickers too, with the arguments
rules_apple passes for a Messages extension (`--include-sticker-content`,
`--stickers-icon-role extension`, `--sticker-pack-identifier-prefix`): in a
`.xcstickers` or `.xcassets` catalog, beside its sticker icon set or not,
for the simulator or a device, from iOS 10 (probes of Xcode's Sticker Pack
Extension template and of a pack of two stickers; `tests/actool_catalog`
ST001). Xcode reads its stickers' `Contents.json` all the same, warning
when one isn't JSON, which this actool refuses; and anything but stickers
in a pack (sequences among them) is refused, not established.

## Assets.car

A BOM store (big-endian): 512-byte header area, blocks 16-byte aligned in
allocation order, the variables table, then the index (at least 256 entries,
else the block count plus one rounded up to 8) and an empty free list.
Variables, in order: `CARHEADER`, `RENDITIONS`, `FACETKEYS`,
`APPEARANCEKEYS`, `KEYFORMAT`, `EXTENDED_METADATA`, `BITMAPKEYS`.

Trees are a 29-byte header (`tree`, version 1, root page block, block size,
entry count, an inline-keys flag, the longest key) and leaf pages: entries
(value block, key block), four zero bytes, then a copy of every key; the
page's length is the block size plus the keys' lengths. When the keys
differ in length the header records 0xffffffff and the page holds no
copies (FACETKEYS with names of different lengths). `BITMAPKEYS` stores
its keys (name identifiers) inline in 1024-byte pages, the others in
4096-byte ones (see "Paged trees" below for trees of more than one page); their value blocks
are allocated in the order a CoreFoundation hash table enumerates the
identifiers (the integer CFNumber hash: the value times 2654435761, 64
bits) when filled with the identifiers in the order their renditions are
first allocated (atlases, which have no identifier, not among them). That
reproduces every catalog examined, including image set catalogs whose
identifiers collide in a three-entry table, which an atlas's 0 would have
grown.

For an app icon: per idiom, an Icon Image rendition (part 220, dimension2
1: the 1024 px image as LZFSE-compressed premultiplied BGRA, named after
the source file) and a MultiSized Image rendition (part 218: a `SISM` list
of the sizes). Renditions are keyed by
(appearance, localization, scale, idiom, subtype, dimension2, identifier,
element 85, part); the tree lists them by key, sorted as bytes (16-bit
little-endian values, so identifier 7412, `f4 1c`, comes after 51442,
`f2 c8`). Their blocks (key, then value) are allocated in preorder of a
balanced tree of the keys sorted by value: the
middle one (the upper of an even number), then the lower half, then the
upper, each the same way. Found by compiling sets of images whose names had
consecutive identifiers: 2000-2008 come out 2004, 2002, 2001, 2000, 2003,
2007, 2006, 2005, 2008; it reproduces every icon catalog in the examples.
Image payloads are an `MLEC` header and `KCBC` chunks of up to a third of
4 MiB of rows, each an LZFSE stream (lzfse.md).

The name identifier: observed for 2,300 names, a 64-bit djb2 of the UTF-8
name with seed 100823, folded by evaluating its four 16-bit limbs, low first,
as a base-33 polynomial, modulo 2^16. Names that collide are renumbered (the
one later in byte order); that renumbering is not reproduced and is refused.

Versions recorded in the car are the Xcode's whose SDK the build targets,
by its version in the SDK's `version.plist` (which gives the Xcode name and
build too): Xcode 27.0's CoreUI 1010, ImageIO 2851, CMPhoto 219 for iOS and
218 for the others; Xcode 27.2's CoreUI 1011 (`CoreUI-1011.4`), ImageIO
2851.1.8 for iOS and macOS and 2851.1.7 for watchOS, tvOS and visionOS,
CMPhoto 222 for all; Xcode 27.3's CoreUI 1011 (`CoreUI-1011.5`), ImageIO
2851.2.5 and CMPhoto 225 for all. Each writes storage 17 and
CoreThemeDefinition 664. Any other Xcode is refused, whose versions would be
recorded wrongly, unless `--config=relax_xcode_version` records the nearest
one's (27.0's before 27.2, 27.3's after 27.3). Those versions are all that
differs between these Xcodes' catalogs: every golden case, recorded again from
Xcode 27.2 (2026-11-01), matched once they were Xcode 27.2's. So did all but 7
of 1,478 compiles by Xcode 27.3 (27C47, 2026-12-24) beside 27.2's on one Mac,
for iOS, macOS, tvOS, watchOS and visionOS (the golden cases, 1,796 random SVGs,
and vector images, PDFs and symbols), up to the orders two runs of one Xcode
vary in; the 7 hold bitmaps of thousands of colours, whose dmp2 stream two
runs of 27.2 choose differently too.

Image payloads under 16 KiB (stride times height) are one LZFSE stream
(`MLEC` version 2, method 4, the stream's length); larger ones are `KCBC`
chunks: as many as the bitmap has 8 KiB, to the nearest, a half up, two or
three, of a whole number of rows each, the remainder in one more (`MLEC` version 3, or 1 where a pixel isn't opaque; 1 in macOS
catalogs). A grey icon's is in chunks from 8 KiB. Rows are 32-byte
aligned (`0x3ef`). Measured over 24 atlas and image sizes, and 38 more
between 8 and 33 KiB.

## Icon Composer documents

rules_apple passes an `.icon` document as an input beside any catalogs
(`actool ... --app-icon Visor CATALOG... Visor.icon`). For Visor's document
(a solid fill, one group of three SVG layers with a neutral shadow and
translucency), Xcode 27.0 writes the same bundle PNGs and partial Info.plist
as for an icon set, and an Assets.car holding, besides Icon Image and
MultiSized Image renditions for phone and pad, the document's colours, a
named gradient, its SVGs as Vector renditions, IconGroup and IconImageStack
renditions per appearance (light, dark, tintable), and flattened 1024 px
Icon Images for the Any, Dark and Tintable appearances. Two runs of Xcode's
actool on the same document differ: the Icon Image renditions are named
with a fresh UUID each time
(`Visor1024x1024_UIAppearanceAny_<UUID>-<pid>-<time>.png`).

This actool writes all of it, and everything but the flattened images'
pixels is Xcode's, byte for byte:
- the document's SVGs as Vector renditions (its PNGs as bitmaps), its
  colours (named `Color-N` in the order Xcode first uses them, equal ones
  shared, `Color-1` white) and gradients (`Gradient-N`, `system-light` and
  `system-dark`);
- for each appearance (light, dark and tintable; `UIAppearance…` or
  `NSAppearanceName…`), an IconImageStack of the background and the groups,
  and an IconGroup of each group's layers: frame, blend mode, opacity,
  glass, blur, specular, translucency, shadow and fill;
- the facets, the appearance keys, the MultiSized Image, the partial
  Info.plist, and the bundle PNGs and `.icns` but for their pixels.

Beside an iOS app's asset catalogs (rules_apple passes them in the same run)
the document's renditions join the catalog's, as Xcode's do: rules_apple's
test catalog, with dark variants, beside Visor's and Isomer's documents, for
the simulator and devices. On macOS too (below, macOS catalogs): the
catalog's atlases at 2x are numbered after the document's own, and images
that would share it (2x, no appearance, translucent colour, small enough to
pack) are refused, its pixels being this actool's.

The rules came from documents written to vary one thing at a time, Xcode's
output for each compared rendition by rendition. Among them, for dark: a
light layer with no fill or opacity of its own for dark takes the
background's light fill (as it is, or with the alpha of its fill's first
colour; a translucent `system-light` becomes a gradient from white to 0.961
grey); a layer is left out only when every appearance hides it or makes it
transparent without glass; and a layer's frame is its image's size times
its group's and its own scale, about the canvas centre. Its left edge is at
fma(-W / 2, S s, fma(S, t, 512 + G)) for a width W, the group's scale S and
translation G and the layer's s and t, in doubles with each product fused
into its sum; its corner is that rounded down, its size the rest of
fma(W S, s, edge) rounded to even (3,840 corners and sizes of our own, half
of them put on whole points). Random documents made after the rules were written then caught what
the targeted ones missed, until a batch caught nothing: five batches, of 60,
100, 100, 150 and 150 documents for iOS and macOS, with no difference left
in the last two. With Visor's, Isomer's and rules_apple's documents, the
probes and the batches, 2,737 compiles are Xcode's.

Xcode's own runs differ in the flattened images' names (a fresh UUID,
process id and time) and in the icon facet's part (220 or 245, at random);
`tools/xcode_equivalence.py` allows exactly those, and, for a document, the
flattened images' pixels. The flattened images (1024 px per appearance for
iOS, 16 to 1024 px for macOS, the smallest packed together) are this actool's own.
For iOS, a document of SVG layers over any fill, in one or more groups that
are each all glass or all flat, is drawn by the glass
renderer (docs/clean-room/icon-renderer.md): Xcode's composite modelled draw
by draw from the layers' polygons and made 8-bit by Xcode's own chain after
the GPU (Display P3 and sRGB 16-bit conversions and the ordered dither, from
measured tables); within one 8-bit level of Xcode's on 99% of Visor's pixels,
byte-exact on most; the rest (PNG layers, opacity, blur, blend modes, SVG masks and filters) and every
macOS size are rendered flat (the fill, then each group's layers back to
front with a blurred, downward-offset shadow; no glass, specular or
translucency), stored as Xcode stores its. An app built that way shows the
document's light, dark, tinted and clear icons as Xcode's does on iOS and
macOS 26 and later, which draw them from the layers. An image rendered flat
comes with a warning that names the settings that kept it from the glass
renderer, and `--config=strict_actool_vector` refuses it.

Xcode's own flattened images make the output Xcode's, byte for byte:
`tools/icon_flattened.py DOC.icon`, run on a Mac with Xcode, compiles the
document with Xcode's actool for iOS and macOS and writes them into the
document's `Flattened/` folder (an `index.json` and lossless PNGs): the
1024 px Any, Dark and Tintable images and the bundle's `60x60@2x` and
`76x76@2x~ipad` icons, which Xcode draws from its 16-bit rendering; and for
macOS the System appearance at 16 to 512 pt @2x and 1024 pt @1x (each size
drawn anew, premultiplied as the catalog stores them) and the icon family's
members. The index names a SHA-256 of the document's other files (each
path, a NUL, its length and its bytes, in byte order of the paths), and
this actool uses the images only while the document still has it: strict
(the default), it compiles a document with a current `Flattened/` folder
and refuses one without, or with a stale one (run the script again after
editing the document). Xcode ignores the folder (its output is the same
with it), and the folder's images are the document's own output, made by
Xcode, not anything of Xcode's. `--config=relax_actool_icon_composer`
accepts a document without them, its rasters this actool's own. The
pixels are Xcode's on the host that drew them: they come from the GPU
(Metal, through RenderBox) and the host's vImage, so another macOS build or
machine can move a few channels by one (Visor's icons drawn on a Nimbus
macOS VM against its release from GitHub's xcode-27 image: 4 of 57,600
channels of one bundle icon), while one host gives the same pixels every
time. The index records the Xcode, machine model and macOS build.

Checked on Xcode 27.2: Visor's, Shireworks', Applications', Monitor's,
Overcast's, Convo's, Nimbus' three and VisorIsomer's documents and a solid
fill, each with its `Flattened/` folder, compiled for the simulator, for
devices (CgBI icons) and for macOS give Xcode's output byte for byte: every
file, and every rendition with its pixels. `tests/actool_icon` checks, off
a Mac, that a folder's images (made up there) are what the output holds and
that a stale one is refused.

`tests/actool_icon` compiles 55 of these documents (Visor's, Isomer's,
rules_apple's, and a sample of the probes and random batches) for the
simulator and macOS, three for devices, and one beside rules_apple's test
catalog, and compares the output with
digests of Xcode's (`tools/xcode_equivalence.py`'s `icon_output_digest`,
made by `update_expected.py` from two runs of Xcode each). CI runs it with
the actool it builds.

Refused, as not established:
- a background or colour too near Xcode's threshold of light to tell which
  side it falls on;
- colour-managed PNG layers, images embedded in an SVG, style sheets with
  comments or `@` rules, `currentColor`, paints with fallbacks or missing references, and keys
  Xcode's documents don't have.

Settings read from 184 more documents of our own (Xcode 27.2, 2026-12-26):
- any setting can be given by appearance or idiom (`…-specializations`),
  blend modes among them. A plain key beside its `-specializations` wins, for
  every key; an earlier note here, that Xcode ignores blend modes by
  appearance, came from documents that had both;
- `color-space-for-untagged-svg-colors: display-p3` changes the SVGs'
  recorded colour space and nothing else, the flattened images included;
- of `features`, `specular-location` and `refractivity` change nothing by
  themselves, and an unknown one is an error of Xcode's. A `specular` of
  `inside` or `outside` and a group's `refractivity` are recorded in the
  group's effects; the flattened image is the same;
- a layer's fill `none` is no fill, and keeps a light layer from taking the
  background's in dark, whichever appearance it is given for. A document's is
  as `automatic`;
- a group hidden in an appearance stays in its stack at opacity 0, its layers
  without glass;
- an SVG's size in per cent is a share of its view box;
- a style sheet's rules for a class or an element count for what follows the
  sheet, and an element's own attribute counts over them; a `<use>`'s
  attributes replace its element's. The SVG standard has both the other way
  round, so an element where they'd differ is refused, as are a sheet after
  what it styles and other selectors;
- names whose identifiers collide are given others by the catalogs' rule
  (below).

What the system draws from (an experiment on the iOS 27 simulator and a
macOS 27 VM, with Assets.car files Xcode compiled from two different
documents and then mixed): every appearance (light, dark, and the Dark,
Tinted and Clear icon styles, on the home screen, Spotlight, the App
Library, Settings, the Dock and Finder) is drawn from the document's layers,
the Vector, IconGroup, IconImageStack, Color and Named Gradient renditions,
about 7 KB for Visor's. The rasters (the flattened Icon Images, 97–99% of
the file, the bundle PNGs and the `.icns`) were never shown; a car without
them drew correctly. They presumably serve systems before 26 and places not
checked (notifications, share sheets, the App Store). Xcode writes them for
a minimum of iOS 26 too.

The layers are structured data, to be reproduced as the rest of the catalog
is. The rasters are Apple's Liquid Glass rendering (rasterized SVGs,
compositing, blur, specular highlights, translucency), which can't be fitted
pixel for pixel from outputs alone. Xcode's own are deterministic on a Mac
(seven runs gave the same pixels; only their names change), but the
Tintable raster came out different on a macOS VM with the same Xcode, while
the Any and Dark ones and the bundle PNGs matched: perhaps because the VM's
graphics are virtualized, so which is "Xcode's" may depend on the machine.
Reproducing them exactly is left for later: the glass renderer is within one
8-bit level on 99% of Visor's pixels (docs/clean-room/icon-renderer.md
names what keeps the rest; the chain after the GPU is exact). Until then a document's rasters are Xcode's only from its `Flattened/`
folder, else this actool's own, which `--config=relax_actool_icon_composer`
accepts.

## Dark and tinted app icons

`--alternate-app-icon` names an alternate icon (repeatable). Beside a
single 1024 px iOS primary icon, each single-size alternate is compiled as
the primary is (its renditions under its own name, dark and tinted images
included) but gets no bundle icons, and each target device's entry in the
partial Info.plist gains `CFBundleAlternateIcons`, before
`CFBundlePrimaryIcon`: each alternate by name, a dictionary of its
`CFBundleIconName` (keys sorted; a device the build doesn't target gets
none, as it gets no icon name). Six probes and rules_apple's test catalog.
Alternates beside a primary of several sizes, alternates of several sizes,
and other platforms are refused.

A single 1024 px iOS icon may have dark and tinted images (`appearances`
luminosity dark or tinted): per idiom, each is a rendition of the 1024 px
image keyed by its appearance (dark 1, tinted 10, named
`ISAppearanceTintable` in the appearance table), its MLEC versions saying
whether it is opaque (2 and 3, or 0 and 1, as other iOS icons'), and stored
as GA8 when its every pixel is grey (2 bytes a pixel, rows 32-byte aligned,
coded as BGRA ones are; a coloured tinted image stays BGRA). So is a grey
1024 px image itself, its bundle PNGs RGBA as any other's (two probes,
simulator and device). The bundle's
icons and the partial Info.plist are the plain icon's. Other appearances are
refused (four probes and Chromium's legacy icons, equivalent but for the
appearance blocks' order).

An icon set entry's `expected-size` and `folder`, an icon generator's,
are ignored (one probe, Valdi's).

Building for iOS without `--include-all-app-icons` (refused, as is
`--alternate-app-icon`), Xcode ignores the app icon sets `--app-icon`
doesn't name, and all of them without `--app-icon`: the outputs are as if
those sets weren't there (three probes, rules_apple's catalog with an
alternate icon). So it does for macOS, whatever sizes the sets hold, and in
folders without a namespace; it says nothing of them (`mac-other-icon-sets`,
`mac-icon-sets-unnamed`, `icon-sets-in-folders`). In a folder with a namespace
an icon set is an error of Xcode's, and refused. Other platforms' are refused.

A folder `X.iconset` of the ten images `iconutil` takes (`icon_16x16.png` to
`icon_512x512@2x.png`) compiles for macOS without `--app-icon` as an app icon
set of those images named by it would, but for the .icns and the partial
Info.plist's entries, which Xcode leaves out. For iOS, tvOS and watchOS it
compiles to nothing (`mac-icon-family`, `mac-icon-family-elsewhere`). Refused:
one beside another or an app icon, or of other files.

## App icon sets with an image per size

Each image is a rendition (part 220) of its scale, idiom, subtype and
`dimension2`, a size's rank among all the set's point sizes; per idiom and
subtype a MultiSized Image rendition lists its sizes (in whole points, 83.5
as 83) with those ranks. An iPhone 60pt@3x image is also written as 90pt@2x
for subtype 1792 (the derived size counts in the ranking). Watch icons
take their role's subtype for the watch size they name (below).
A single-size watch icon (one universal image for watchOS, 1024 pt, as
Xcode makes it from watchOS 7) compiles as a watch icon of that size and
scale 1, subtype 0: one icon image and a MultiSized Image of the one size,
and the partial Info.plist naming it (three probes and one of the corpus's
catalogs, watchOS 7 and 10).
In BITMAPKEYS a subtype is a bit from a list (0: 0, 320: 8, 384: 9, 340: 13,
390: 14, 1792: 16, 430: 23, 484: 24, 502: 28); size and layer are tracked too.

A watch icon's subtype, by role and by the `subtype` its entry names:

| Role | 38mm | 40mm | 41mm | 42mm | 44mm | 45mm | 49mm |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `appLauncher` | 0 | 340 | 430 | | 390 | 484 | 502 |
| `notificationCenter` | 320 | | | 384 | | 484 | |
| `quickLook` | 320 | | | 384 | 390 | 484 | 502 |

`companionSettings` (29 pt at 2x and 3x) is subtype 0, and
`watch-marketing` (1024 pt) idiom 6. The roles and sizes that Xcode calls
unassigned (15 tried) are left out with its warning. Each subtype's icons
have atlases of their own; an icon that is its subtype's only one packs with
the image sets' images there that are as opaque and as grey as it is
(*Packed images*), and is stored on its own beside others. Icon sets that
`--app-icon` doesn't name are left out, as for iOS.

A device build's `Assets.car` is the simulator's. Its bundle icons are
too without `--compress-pngs`; with it, those copied are converted as
[pngcrush.md](pngcrush.md#a-device-builds-app-icons) says, and those an icon
of all sizes has resampled are CgBI PNGs (above): 40 builds of five catalogs
for the device and the simulator, with and without the flag, for iOS 13 and
16, and 59 more icon sets of other PNG formats. A translucent icon of all
sizes is refused for devices.

An icon set's atlases share their scale and idiom with the catalog's
image sets: Xcode indexes them together in the image sets' group order
(translucent colour, translucent grey, opaque colour, opaque grey), the
icons being opaque colour images, and packs the icons together with that
scale and idiom's opaque colour images (12 probes of iPhone image sets
beside an iPhone icon set, and one corpus catalog). This actool does both,
for an opaque colour icon set: where image sets pack images at one of the
icon set's scales and idioms, its icons there join those images' opaque
colour group, next-fit as the icon set's own atlases are (the refusal for
an image fitting a closed atlas doesn't apply), each keeping its icon key;
an atlas of icons alone is encoded as the icon set's own are. Nine
catalogs (opaque, translucent, grey and mixed images, at 2x and 3x, nine
images, iPad and universal ones) are byte-identical to Xcode 27.2's
(tests/actool_catalog, `icon-imagesets-*`). Translucent and grey icons join the group
of their own kind the same way, an icon alone at its scale and idiom too:
with images of its kind it is packed, even with a single one, and beside
images of other kinds only it stays on its own. Of images and icons of
equal area the icons are packed last, whatever their identifiers, on
watchOS too (`icon-image-ties`, `watch-icon-image-ties`); ported tools 0.0.27
to 0.0.176 took them by identifier, without a warning. macOS's icons pack by
the same rules, alone or beside images (`mac-icon-*`): 560 random catalogs of
an icon set, whole or in part, opaque, translucent, grey or mixed, beside none
to nine image sets, with Xcode's atlases in all of them (their members, their
order and where one ends), and the bytes the same wherever this actool
compiles them. The others lack one of the four images `NAME.icns` is made of, which
Xcode then makes from another by a rule not established; they are refused.
Ported tools up to 0.0.179 stored a macOS icon's opaque images as translucent
ones (chunks' version 1, atlases named `S.0.0`), without a warning. Universal image sets are indexed apart (seven probes).

That was measured on 2026-12-27 with Xcode 27.2's actool in the Juicebox
container (macOS 27.0.1): 209 own catalogs of one or two
small icons (20, 29 and 40 pt, iPhone and iPad, 1x to 3x; opaque, translucent
and grey ones of both) without image sets, beside one or two of each kind,
beside all kinds, and beside images of the icon's area (18 of them watch
icons). All are byte-identical
(`lone-icon-and-images`), and so are 400 random ones, seed 839199410, drawn
after the rules were pushed. That container has no
`pngcrush`, so Xcode's actool leaves out the icons it would copy into a
device's bundle; where a catalog has one it was compiled without
`--compress-pngs`, by both.

The same day on a Mac (macOS 27.0.1, Xcode 27.2): 21 of those catalogs have the
container's bytes and this actool's; so have 12 with bundle icons, compiled with
`--compress-pngs`; and the golden cases this added or uses (seven) come out as
stored. Of 40 watchOS catalogs drawn at random (a fourth set of them) 33 have
the same bytes in the container and on the Mac, and the other 7 are watch images
Xcode itself writes one way or another from run to run. Against the Mac's this
actool has 33 the same (9 with a warning), refuses 1, and 6 differ, each of them
with the warning that images of watch sizes without their own may differ; none
differs without one.

For the simulators the bundle's 60pt@2x and 76pt@2x icons are the set's
files, copied. In the partial Info.plist each target device's entry
(`CFBundleIcons`, `CFBundleIcons~ipad`) names the icon and lists the
bundle icons it has: iPad's lists the iPhone one first when both are
targets and only when it has its own; a set without one lists none for
that device. For iPad alone an App Store (`ios-marketing`) image also
gives `CFBundleIcons` with the name only. The App Store's 1024pt image is
idiom 6 with a MultiSized Image of its own, ranked among the sizes;
legacy slots (iPhone 57pt at 1x and 2x, iPad 50pt and 72pt at 1x and 2x)
are compiled as any other (20 probes, missing and legacy slots, App Store
images, one device or both). A single-size set's bundle icons are both
written whatever the target devices, each device's entry listing them as
for both and naming the icon only for a target; building for iOS, a set's
`mac` images are ignored (mypod's), and a set of only those compiles to
nothing (no Assets.car, an empty partial Info.plist; Flutter's macOS
template). With no image for any target device, Xcode compiles another
device's (an iPad set for iPhone alone); that is refused.

An iOS icon of all sizes (Xcode's "All Sizes": entries of idiom
`universal` and platform `ios`, any sizes, the 1024 pt one without a
scale) is compiled as an iPhone set and an iPad set of the same entries:
each size for both idioms, the 1024 pt image at 1x among them, and the
iPhone XR's 90 pt @2x from 60pt@3x as above. Its bundle icons aren't
copied: with a 1024 pt image both are resampled from it as a single-size
icon's (Resampling), whatever its other sizes and target devices, each
device's entry listing them as a single-size icon's; without one there
are none. 25 random sets of 3 to 16 sizes, opaque and translucent, with
and without a 1024 pt image, for both devices and (six) each alone, and a
corpus set (`tests/actool_catalog/cases/universal-icon`). A grey icon (every
pixel R = G = B, whatever the PNG's colour type) is stored as GA8, as
image sets' are: GA8 atlases named `S.O.1` (rows 32-byte aligned; an
opaque one's padding is alpha 255, but not the bytes aligning its rows)
and links of pixel format GA8. Icons under 40 pixels are packed too. A
GA8 bitmap is chunked from 8 KiB, opaque or translucent, in as many chunks as
a colour one of its size (*Assets.car*). An earlier measurement here had a
translucent atlas of 11,648 bytes in one stream, from an Xcode not recorded;
27.2 writes six like it in two.
That is the corpus's two grey icon sets, Lynx's (RGB files) and QReader's
(greyscale PNGs and a colour-mapped one), byte-identical. Sets mixing grey
and colour icons are refused. A watch app's partial Info.plist names the icon only. A
macOS catalog has no appearance table, key semantics 1, the key format
(appearance, localization, element, part, size, identifier, dimension2,
layer, scale) and no idiom or subtype; `NAME.icns` holds the 16pt and
128pt images (`ic13`, `ic11`, `ic04`, `ic07`, in that order): PNGs as
ImageIO writes them (as for simulators, but EXIF without ColorSpace, and
libpng's smaller window for data of 16 KiB or less) and, for `ic04`, ARGB
planes run-length coded greedily (runs of 3 to 130) and cut off at 1,024
bytes, the pixels' own size, whatever they still had to say (an image with
hardly a run loses the end of its blue plane: 22 of 97 random icon sets, and
48 made to land on either side), each from the image
premultiplied and back, rounding to nearest both ways (a fully transparent
pixel's colour is lost: Flutter's macOS icons, every pixel of all four).

An icon's `MLEC` version says whether it is opaque, on macOS too: 2 (one stream) or
3 (chunks) when it is, 0 or 1 when it isn't, per standalone image and per
atlas, whose name's middle number is 1 when opaque and 0 when not
(Google Maps' and Firebase's example icon sets, and probes at 20 to 167
pixels). Translucent and opaque icons are packed apart, as image sets'
are: at a scale, each opacity's icons fill their own atlases, and an
opacity's only packable icon is stored on its own (Flutter's gallery, its
one opaque iPad icon at 1x standalone beside an atlas of translucent ones).
Atlases of both opacities at one scale aren't established and are refused.
An icon, or an atlas of icons, of
fewer than 4,096 bytes (rows aligned to 32) is stored with method 1, a
run-length coding, opaque or not (3,840 bytes are, a grey icon of 40 pixels;
4,096 aren't, a colour one of 29 in an atlas of 32), or with method 0, its
rows as they are, where the coding is no shorter (a grey icon of 29 pixels;
own images whose coding is as long, 2 bytes shorter and 2 longer;
`icon-gray-small`, `icon-gray-small-atlas`). Ported tools 0.0.27 to 0.0.176 stored
grey icons of 40 pixels in LZFSE instead, without a warning, and so an atlas
of one small icon (`icon-atlas-small`). Method 1: after `MLEC`, the version (2 opaque, 0
not), 1 and the length, the pixel format (4, BGRA; 3 for GA8), width,
height and each row's offset from the format, then each row's runs, a count
with the top bit set followed by one premultiplied pixel, or a count
followed by that many pixels. A row equal to the one above takes its
offset (an equal row further up doesn't). A run is taken, greedily from the
left, where it spans more bytes than its pixel and two counts: four pixels
and up in BGRA, six in GA8 (a run at a row's start, middle and end, two
runs side by side, rows of runs from 1 to 20 pixels; 13 probes). Xcode ignores entries that aren't iOS icon slots (Flutter's
iPhone 40 and 60 pt at 1x, iPad 76 pt at 3x, which this actool leaves out
too: one probe of a Flutter set, byte-identical); this actool compiles the
current and legacy slots (iPhone 20, 40 and 60 pt at 2x and 3x, 29 pt at
1x to 3x, 57 pt at 1x and 2x; iPad 20, 29, 40, 50, 72 and 76 pt at 1x and
2x, 83.5 pt at 2x) and the App Store's 1024 pt, and refuses the rest.
CarPlay's 60 pt icons at 2x and 3x (idiom 4, its own multi-size index and
images, as an iPhone's) go with an iPhone build (without one they are
refused). An image the set has but no slot uses (only a file name, perhaps
`unassigned`) is ignored (five probes and four corpus catalogs).

## Packed images

Small images are packed into atlases
(`ZZZZPackedAsset-<scale>.<1 if opaque>.<1 if grey>-gamut0`, element 9, part
181, layout 1004); each image is then a rendition of layout 1003 with a
`KLNI` TLV (0x3f2): its x, y, width and height in the atlas, then `0c00`, a
32-bit length, and the atlas's key as (attribute, value) pairs of 16 bits in
attribute order, ending with four zero bytes. Measured over 70 random sets
and every icon set in the examples:

- BITMAPKEYS' blocks follow a table of the identifiers, filled in the
  order their renditions were first allocated: CoreFoundation's number
  hash, bucket counts and linear probing (as CFBasicHash.c publishes), but
  growing as soon as an insertion takes it past its capacity, not before
  one would. 7, 13, 23 and 41 buckets grow on the 7th, 12th, 20th and 33rd
  entry, and a full 3-bucket table before the 4th. That reproduces all 258
  catalogs of the 350-catalog comparison with BITMAPKEYS. The 14 of them
  that CoreFoundation's own growth missed all have atlases, identifiers
  sharing a bucket, and a count at or past a capacity, so where the table
  grew shows. The same holds through every growth up to 6,000 entries
  (41 catalogs of random names at 51 to 673 entries, three at each
  growth, the 52 and 85 to 88 this comparison left open among them, 18
  of 126 to 1,000 colour sets, and catalogs of 1,001, 1,500, 2,047, 2,048,
  2,500, 4,000 and 6,000 image sets and sprite atlases of 1,150 and 3,000
  images, byte for byte); more than 6,000 aren't pinned and are refused.
- Per (scale, idiom, subtype), images are taken largest area first, equal
  areas by name identifier. One of more than 18,050 px² × scale is not
  packed; neither is the only packable image of a group.
- Atlases are split as Xcode's packer is asked to (traced through
  CoreThemeDefinition's `TDPacker` on 2026-12-07): an atlas takes the images
  whose cumulative area stays below the cap (k of them) and packs them; the
  packer reports its count of empty nodes, E. If more than E images remain,
  the next E are packed too: when the atlas's size is unchanged by them, the
  atlas takes them and one more, whatever that does to its size; otherwise,
  as when at most E remain, it takes just one more (next-fit). The next
  atlas starts after it. The empty-node count is every empty leaf of the
  packer's tree, zero-sized ones included, except that a root grown around
  an older root counts the older root as one node without looking inside
  (370 of 370 counts probed directly). Exact on 162 catalogs of equal
  images (2 to 103 of them, 1x to 3x) and 70 of random mixed sizes; before
  it was traced, next-fit alone gave Xcode's atlases in 296 of 300 equal
  catalogs and 158 of 200 mixed ones, and a catalog where the next image
  fit the closed atlas was refused. An icon set's icons are packed next-fit
  (two probes at 3x, 560 catalogs for macOS).
- An appearance's images, an idiom's, those of both, and symbols' bitmaps fill
  as many atlases as they need, each group's with a dimension1 of its own from
  0 in the order above, 16-bit ones too. 440 random catalogs of up to 16 image
  sets with dark, light and high-contrast images on five platforms filled up to
  five atlases for an appearance. 160 of images for idioms filled up to four for
  an idiom, 8-bit and 16-bit, and for an appearance and idiom together up to
  four 8-bit and three 16-bit ones. 270 of up to 40 symbols beside image sets,
  for iOS, macOS and watchOS, filled up to three, 21 of them also with a 16-bit
  rendition (`dark-second-atlas`, `symbols-second-atlas`).
- Within an atlas, Jake Gordon's growing binary-tree packer, with blocks of
  (w + 2, h + 2) placed 2 px in. Each side of the atlas is the root's, plus
  one, rounded up to even.
- The atlas's rows are stored bottom-up (the rectangles' y counts from the
  top); each image is surrounded by a copy of its edge pixels one pixel
  wide, the rest transparent.

### Storage Xcode's choice isn't established for

`--config=relax_actool_storage` (`RULES_APPLECROSS_RELAX_ACTOOL_STORAGE=1`)
accepts, for every image, the storage this actool chooses where the rules
for Xcode's aren't established, rather than refusing the catalog:

- **dmp2:** a palette's stream near mode 1's margin, mode 1 in strips,
  ties between palettes or a 16-bit image's modes, palettes and 16-bit images in strips, each taken as
  for a bitmap this actool draws from a vector image.
- **Bitmap keys:** bitmap keys in CoreFoundation's order for an identifier
  count whose table growth isn't pinned.

The images and their pixels are the same; only how they're packed or
encoded may differ from Xcode's. Of 300 probe catalogs of equal images,
from 1x to 3x, 296 compile byte-identical with it, among them 82 of the 86
that are refused without it. The four others, tall images at 1x, are packed
otherwise. tests/actool_catalog's RS219 and RS229 are two of those 82:
refused strictly, and Xcode's with the config.

## Paged trees

A tree whose entries don't fit one page (126 at `BITMAPKEYS`' 1024 bytes,
510 at the others' 4096: the block size less 16, over eight) is a B+tree.
Entries are inserted one at a time in the order their blocks are allocated
(above): each into the leaf whose last key is the first not below it (the
last leaf past them all), in key order. A leaf one entry over its capacity
splits, the left keeping the larger half (64 of 127, 256 of 511); the new
leaf is the next block allocated, right after the entry's own, and at the
first split the index page is the one after that. Leaves link forward and
backward (fields 2 and 3 of a page's header). The index page (its header's
first field 0) lists each leaf but the last as (page, its last key), then
the last leaf's page where a leaf's four zero bytes are, then copies of
those keys when the tree copies keys; the tree's header names it as the
root. Reproduced, page by page and block by block, for every tree of 41
probe catalogs of 127 to 1,000 colour sets (`RENDITIONS` and `FACETKEYS`
paged from 511 entries, `BITMAPKEYS` from 127) and of catalogs of 1,001 to
6,000 image sets. More than one index page isn't established and is
refused.

Names whose identifiers (CoreUI's hash, above) are alike: Xcode takes the
names in byte order (`compare:`, uppercase before lowercase) and gives a
name whose identifier is taken, by an earlier name's identifier or by the
identifier it was given instead, another: the 64-bit hash state's four
16-bit limbs XORed together, plus one, and one more for each time that is
taken too. Established over 257 colliding names (chosen names of one to
eight characters, random pairs, Xcode's own 3,000-image sprite atlas with
144 collisions, a chain where a name's identifier was another's
replacement, a replacement that was taken, three names alike, and a case
pair), every one as Xcode's. A collision among names this actool doesn't
pre-assign (an Icon Composer document's layer names) is still refused.

A name whose identifier is 0, one in 65,536, is refused, whatever it names
(`s21012` and `s32519`, found among 8,000 symbols; 192 catalogs of ours with
one as an image, a colour or a data set, alone and among 1, 5 and 19 others,
eight runs each, and two catalogs of 20 symbols, on 2026-12-28). Xcode leaves
such an image's, colour's or data set's name out of `FACETKEYS`, alone in a
catalog it writes it without an identifier, and it gives a symbol the
identifier of another name plus one, not the same one's in every run.
Other kinds weren't measured, and are refused the same way.
`--config=relaxed` stores 0, with a warning.

## Sprite atlases

A sprite atlas (`.spriteatlas`, SpriteKit's texture atlas in a catalog)
packs its image sets' images into atlases of its own, explicitly, whatever
their size. Established over 44 probe catalogs (trimming from each side, a
clear image, grey, colour and opaque images, one to three scales, 40 images
of 300 by 300 and one of 3,000 by 10, atlases in plain and namespacing folders,
beside plain image sets, and 30 random atlases) and Xcode's four SpriteKit
templates, byte-identical for iOS, macOS, tvOS and watchOS:

- **Its images.** Each image set is read as any other (its facet, its
  rendering intent). Each image is trimmed to the rectangle of its pixels
  that aren't fully transparent; a fully transparent one to its top-left
  pixel. Its rendition (layout 1003) is a link, as a packed image's, at
  its trimmed size: its whole size in `0x3e9`, the trimmed size in `0x3eb`
  and the header, its place in the atlas in `0x3f2` (the atlas's key
  includes the sprite atlas's identifier), and, when trimmed, `0x3f3` last:
  `0x3f3` itself, a zero, its whole width and height, then the rectangle
  kept, from the top left. It keeps its own pixel format, GA8 for a grey
  image.
- **Its atlas per scale** (`ZZZZExplicitlyPackedAsset-<scale>.0.0-gamut0`,
  element 9, part 181, the sprite atlas's identifier): ARGB and sRGB for
  every image, grey and opaque ones too, the opacity and greyness in its
  name always 0. Images are taken largest trimmed area first, equal areas
  by identifier, and packed as image sets' atlases are (the binary-tree
  packer, 2 px in, each side the root's plus one, rounded up to even). An
  atlas holds the images whose cumulative trimmed area stays below 0.85 of
  2048 by 2048 (between 3,564,800 and 3,566,400 from probes of 40 by 40 to
  512 by 512 images and Xcode's grid tile set template; the same at 2x),
  then as many more as the packer's empty nodes allow, as an image set's
  atlas does (above); the next atlas (`dimension1` 1, 2, ...) takes the
  rest the same way, each laid out as an atlas of its run alone (probes of
  12 catalogs of 20 to 3,000 images, one to three atlases, equal, trimmed,
  mixed and random sizes: every packer call Xcode's). An atlas's size isn't
  capped: 17 images of 512 by 512 pack to 2572 by 2058. After `0x3e9` it lists its images as an icon
  stack lists its layers (`0x3f4`, `0x3fc` to `0x3fe`), by identifier: an
  empty rectangle, blend 0, opacity 1 and the image's key; no flag, blur or
  fill; no effects.
- **Its list of names** (element 9, part 127, scale 1, its identifier;
  layout 1005, named `CoreStructuredImage`, no size or pixels): `0x3ec`
  (eight zero bytes), `0x3ee` 1, and `0x3f5`, a count, a zero, then each
  image set's name's length and bytes, ignoring case as ASCII lower case
  does (`_x`, `a b`, `a-b`, `a.b`, `a10`, `A2`, `a9`, `alpha`, `Beta`: one
  probe of 13 names). One list, at 1x, for every scale. An image
  set that gives no image isn't listed, but for one with a universal 3x image for
  watchOS (without an appearance), tvOS or visionOS (160 probes).
- **Its facet:** its name (a namespacing folder's prefix included), element
  9 and its identifier. Its image sets are named with that folder's prefix
  but not the sprite atlas's.

Refused, not established: images other than PNGs, images for an
appearance or an idiom, resizable images, colours beyond sRGB, image set
names other than ASCII, anything but image sets in a sprite atlas, keys in
its `Contents.json` but `info`, and an atlas without images.

## dmp2

Image sets, and tvOS's and visionOS's image layers, are stored as `MLEC`
(version 2 when opaque, otherwise 0; method 11) wrapping `01 00 00 00`,
`04 00 00 00`, a length and a zero word, then a `dmp2` stream: `dmp2`, a
mode, `01 0a 04`, the width and the rows per strip (16 bits each), and by
mode the strips' data. Image sets and a stack's back layer are opaque when
every pixel is; a stack's other layers when their PNG has no alpha (no
colour type with it, no `tRNS`), whatever their pixels. Modes 2 and 3
compress strips of as many rows as fit 2 MiB, each on its own: in mode 2
their data per row rounded up to 16 bytes (a 1024 px image is four strips,
291 rows each, the last 151), in mode 3 the rows' pixels unrounded (two
corpus images 750 px wide, 699 rows a strip, and a probe 601 px wide; a
16-bit image's mode 3 is unprobed, and refused where rounding would
matter). Each mode-2 strip is transformed as an image of its own. Modes:

- 1: the premultiplied BGRA pixels as they are;
- 3: a 32-bit length and those pixels compressed: from 4096 bytes on as the
  reference LZFSE encoder compresses them (`lzfse_encode_buffer`), and below
  that as raw LZVN (libcompression's `COMPRESSION_LZVN`, the reference
  `lzvn_encode_buffer`), even where that is larger than its input, which
  LZFSE would store uncompressed instead (48 palette indices as 52 bytes;
  a single-colour 100x100 image's indices are LZFSE although raw LZVN would
  be smaller);
- 4: a palette (count, at most 256, and entry size 4, 16 bits each;
  premultiplied BGRA entries), then a 32-bit length and the 8-bit indices
  compressed the same way;
- 2: a 32-bit length and, compressed the same way, a lossy predictive
  transform padded with zeros to a multiple of 16 bytes: the alpha plane
  (one byte per pixel), one predictor code per row, then the high bytes
  and then the low bytes of three 16-bit values per pixel.

Xcode writes whichever of modes 2, 3 and 4 (when there are at most 256
colours) is smallest, unless mode 1 is chosen instead (below).

The palette starts in ascending order of the 32-bit little-endian entries
and is then sorted with macOS's `qsort` (FreeBSD's, whose order among
equal keys is part of the output: insertion sort up to 7 elements, a
median-of-three or ninther pivot, a bounded insertion fallback when a pass
swaps nothing, heapsort past a depth of 2 log2 n) by the XOR of each
entry's four bytes. Both example palettes and every probe agree.

Mode 2 converts each premultiplied pixel to YCoCg with truncating (C)
division, losing a bit of G and B: `Co = (B - R) / 2`, `t = R + Co`,
`Cg = (G - t) / 2`, `Y = t + Cg`. Each row picks a predictor, applied to
all three values: 0 zero, 1 left or up (left when |U - UL| <= |L - UL| in
Y), 2 left, 3 up, 4 `(L + U + 1) / 2`. At x = 0 the prediction is the
pixel above (0 for codes 0 and 2, and in row 0); in row 0 it is the pixel
to the left. Residuals are sign-magnitude, `2|r| + (r < 0)`. Row 0 weighs
codes 0 and 2, later rows all five. Each row's cost is the sum of
`ln(1 + |r|)` over its residuals in single precision (`logf`), added value
by value, except that predictor 1's adds each pixel's three values first
and then the pixel. Codes are tried in the order 0, 2, 3, 4, 1, and a row
takes the first whose cost is lowest (4 goes before 1: 119 grey rows where
the two alone tie exactly, one of them a corpus image's; no colour row was
seen to tie them exactly). The summation order is what
decides between rows that 1 and 2 predict alike (common: the row under an
atlas's empty top row). The rule was fitted on 15 such rows, the only
ties left among 9,564 rows of probe and corpus images; it then held for
all 1,769 more in images made to tie after it was written, and for every
row of every mode-2 image decoded: 16,956 colour rows, 3,781 rows of
16-bit renditions and 3,720 grey rows. In double precision, or with
`log2` in single precision (tried before), those ties go undecided, which
kept such images refused.
Apple's `logf` and `ln` rounded to single precision first differ at
|r| = 73,908, beyond a 16-bit residual.

A greyscale image (GA8, below) is the same with 2-byte pixels: the stream
header's last byte and the body header's second word are 2, mode 3 holds
premultiplied grey and alpha per pixel, and mode 2 the alpha plane, the
row codes and one 16-bit residual per pixel (high bytes, then low), the
predictors working on the grey alone. No palette was seen for one, even
of 16 grey-alpha pairs. Grey rows' costs are the same sums of the one
value, so their ties go by the order above. Where modes 2 and 3 are as
long, Xcode takes mode 2 (two symbols' atlases, 224 and 291 bytes
compressed).

An image of more than 4 MiB (4 bytes a pixel) is `MLEC` with flags 1 (3
when opaque), method 11 and a count of `KCBC` chunks: each `KCBC`, two zero
words, its rows and its length, then the `01`, `04`, length, zero header and
a `dmp2` stream of those rows alone (mode chosen per chunk). A chunk is as
many rows as fit 4 MiB: 1441 px wide, 727, 727 and 706 rows. A GA8 image is
chunked as its BGRA rows would be (4 MiB of 4 bytes a pixel), the header's
second word 2; its mode 3 strips are 2 MiB of unrounded 2-byte rows, so a
chunk's rows are one strip, and its mode 2 strips are a colour image's
(three probes of over 4 MiB, 1100 to 1501 pixels wide, and Chrome's
862-pixel menu shadow in strips of 809 rows).

Mode 4 has a second form, also a candidate in the competition for the
smallest: at most 256 premultiplied colours without their alpha, the
entry count's companion 3 (not 4) and each entry's fourth byte 0, then the
alpha plane and the index plane compressed together (WebRTC's incognito
banner, 152 such colours where its colours with alpha number 204; 63 of
the examined streams have it).

Pixels are premultiplied as `(c * a + 127) / 255`, after any colour
conversion (below). A palette that would
need strips (over 2 MiB of indices) is not established and is refused.
A palette with alpha apart needs strips sooner, its alpha and index planes
being 2 bytes a pixel: in a full 4 MiB chunk whenever twice the width
isn't a multiple of 16. Splitting can only make a stream larger (a length
more, and less for the compressor to share). So where it is no smaller
unsplit than another stream it can't be chosen, and isn't: a launch
screen's two 1125 x 932 chunks, which Xcode stores as plain palettes, and
14 probes of chunked images, byte-identical. Where it might be smaller,
how Xcode splits it isn't established, and the image is refused. Every layer in the
examples uses mode 4. Where a row's predictor isn't established and mode 2
could be the smallest, the image is refused; so is a tie between its two
palettes (each accepted with `--config=relax_actool_storage`, above). Of a
colour image's modes as long as each other, Xcode takes 2, then 3, then 4 (164
of 164 probes: 152 of 3 and 4, 7 of 2 and 3, 4 of 2 and 4, and one of all
three; `tests/actool_catalog/cases/TI00*`).
Mode 1 stores the pixels as they are after the header, with no length
(BGRA, or grey and alpha for GA8): images of fewer than 8 pixels (1x1 to
1x7 and 2x2, opaque, translucent, black and white), and images the chosen
mode doesn't compress into a buffer 4 bytes smaller than the pixels. LZVN's
encoder gives up 9 or 10 bytes short of its buffer's end, depending on the
data, so an image whose stream would save 9 bytes on mode 1 may be stored
either way, and the test is the encoder's own: mode 1 when
`lzvn_encode_buffer` into the pixels' size less 4 bytes fails. That matches
194 of 194 small mode-2 images within 30 bytes of the margin, and 1,355 of
1,355 small random images (gradients with noise and with copied pixels,
4 to 16 pixels a side) compiled byte-identical; 245 more were refused for
their row predictors before their rule above was found, and were not
compiled again. A stream compressed with LZFSE (4096 bytes of data on)
gets the same test with `lzfse_encode_buffer`, which gives up where a
block won't fit, 8 to 10 bytes short of the buffer's end: 373 of 373
random images of 4,096 to 16,384 bytes within 70 bytes of mode 1 compiled
byte-identical (the encoder stored 79 of them as mode 1, and at 9 bytes
short went either way, as the test predicts). A palette's indices
are compressed with room for the raw pixels: 4,352 random ones of 200 or 256
colours stay LZFSE blocks longer than themselves (12 probes). A palette's
stream near the margin, and an image that would be stored as mode 1 in strips, are not
established and are refused. Greyscale images are given the same test,
unprobed near the margin.

## Colour-managed PNGs

Xcode converts an image set's or app icon's PNG with an ICC profile other
than sRGB IEC61966-2.1's, GIMP's built-in sRGB, or a grey profile with
sRGB's tone curve (two variants) to sRGB (each of the
corpus's 20 profiles compiled on an opaque gradient differs from the
gradient alone). ImageIO's image drawn into an 8-bit sRGB `CGContext` gives
Xcode's pixels exactly: compiling those pixels untagged gives Xcode's
output for 64x68 images (a 16-level colour cube and a grey ramp) with
Display P3, Adobe RGB, Generic RGB, ITU-709, ITU-2020, ROMM, DCI-P3, ACEScg
and sRGB profiles. A wide-gamut profile adds a 16-bit extended-sRGB
rendition beside the 8-bit one, but only for an image with colours well
outside sRGB (below). A PNG with a `gAMA` other than sRGB's is converted too
([below](#gammas)). `cHRM` without `gAMA`
changes nothing, whatever its primaries (Photoshop's sRGB rounded to
31269, 32899, ..., P3's and odd ones, each against the same image without
it; `tests/actool_catalog/cases/png-chromaticities-alone`), with or
without a profile; nor does an `sRGB` chunk. In the 809-catalog corpus
this made 20 more catalogs byte-identical (Photoshop exports carry such
a `cHRM`).

This actool converts any RGB profile with colorants and one curve for all
three channels, in the forms below, and refuses the image where Xcode
would add a 16-bit rendition (`colour.rs`). The conversion below equals
that drawing for all 16,777,216 colours of Generic RGB, ITU-709, Display
P3, Adobe RGB, ROMM, ITU-2020, DCI-P3 and ACEScg. Translucent pixels are
converted, then premultiplied. Refused:
- profiles with lookup tables (`A2B0` and the like);
- a different curve per channel (below);
- curves not established (below);
- a profile beside an `sRGB` chunk, which wins over it (as the format has it, a
  PNG holds one or the other);
- a profile beside a `cHRM` that isn't a display's (below);
- greyscale PNGs with other profiles than those with sRGB's tone curve;
- indexed PNGs with colours outside sRGB, by a profile or by a gamma and
  `cHRM`: Xcode adds no 16-bit rendition to an opaque one, but one to one with
  transparency (a probe each).

A profile is what counts beside a `gAMA`, whatever the gamma, and beside a
`cHRM` that a display could have: 300 image sets with a Display P3 profile, 206
of them with a `gAMA` of 20000 to 220000 too, and chromaticities near those of sRGB,
Display P3, Adobe RGB and others or drawn at random with the white point inside
the triangle, compiled byte-identical. Beside some other chromaticities, not
all, Xcode leaves the profile out and stores the pixels as they are. This
actool refuses those whose white point isn't inside the triangle of red, green
and blue by a twentieth of its area on every side.

A greyscale PNG keeps its pixels with any grey profile (`GRAY`, `XYZ`) that has
sRGB's parametric curve, ours too (`png-grey-profiles`,
`png-gamma-beside-profile`). Curves of gamma 1, 1.8 and 2.2 convert them, by a
rule not measured.

What compiled byte-identical against Xcode 27.0:
- Generic RGB and ITU-709: 50 image sets (gradients, noise, few colours
  and patterns, opaque and translucent, 6 to 300 px; 14 more were refused
  for their row predictors, before their rule) and 6 icon sets (a single
  1024 pt image, an image per size, legacy slots).
- The corpus's display profiles and the wide-gamut system profiles, on
  grey, muted, gradient, noise, pastel (also translucent) and saturated
  images, with their 16-bit renditions (below): 59 of 63 image sets, the
  rest refused for their row predictors before their rule.
- Profiles of our own with Generic RGB's colorants and each curve form:
  44 image sets, the rest refused for their row predictors before their
  rule.
- A display profile's icon sets (single size and an image per size).
- RxExample's catalog, an app icon with a display profile whose curves
  are 1024-entry tables, a WebRTC catalog with a Display P3 image, and
  rules_xcodeproj's, whose display profile gives its image a 16-bit
  rendition: the 350-catalog comparison went from 98 byte-identical to 101.

### Gammas

How ImageIO takes a PNG's `gAMA` (in units of 1/100000) and `cHRM`, from the
colour space it gives images of ours (`CGImageGetColorSpace`, 409 of them)
and their pixels drawn into an 8-bit sRGB `CGContext`:

- An `sRGB` chunk makes it sRGB, whatever the others say, before or after it.
- Alone, or with sRGB's `cHRM` (also as Photoshop rounds it), a `gAMA` of
  45445 to 45464 is sRGB's. Alone in a colour image, so is one of 219998 to
  220002, a gamma written the wrong way round; not in a grey image, nor beside
  a `cHRM`.
- Any other is a gamma of `round(25600000 / gAMA) / 256`, converted as the same
  `curv` gamma of a profile, with sRGB's primaries or, by its `cHRM`, Display
  P3's: 45000, which some editors write, is 569/256.

A `gAMA` of 0, under 20000 or over 200000, a grey image's and other primaries'
are refused.

123 of our image sets with gammas in colour PNGs, opaque, translucent, indexed
and beside vector images, and three icon sets, compiled byte-identical.

### 16-bit PNGs

An image set's 16-bit colour PNG is stored in 8 bits: each sample, not yet
premultiplied, is dithered by its pixel's place, `floor((v + 128 - o) / 257)`,
`o` from the tile of 127 by 127 offsets Icon Composer icons are dithered with
([icon-renderer.md](icon-renderer.md)), alpha as well, and the colours are then
premultiplied. (139 image sets of ours, of one colour or of random ones.) A Display P3 one's samples are first converted to sRGB's in 16 bits, by
the same tables and matrix as an icon's. An image of 8-bit samples written twice
comes out as the 8-bit image.

Refused: a grey one, or one whose pixels are all grey, to which Xcode adds a
16-bit rendition (`GA16`); a Display P3 one with colours outside sRGB, whose
16-bit rendition is computed in floating point with a power function of its
own; other profiles and gammas; a transparent colour (`tRNS`); and an icon
set's, resampled at 16 bits, unless it is an 8-bit colour image's.

### CgBI PNGs in image sets

An image set may hold a PNG as Xcode writes one into an app (`CgBI`). Its
pixels are taken as they are stored, premultiplied, blue first; with the flags
0x50002006 the image is opaque, whatever its alpha says (12 image sets, and
those in atlases). Other flags, and colours beyond their alpha, are refused.

### Curves

- `curv` with no entries, or gamma 256/256: linear.
- `curv` gammas 460/256 and 461/256: 1.8 with the toe (below); 502/256: its own
  gamma with the toe; 561/256 to 565/256: the 2.2 path (below); 614/256: that
  path with 2.4; any other from 128/256 to 1280/256: that path with its own
  gamma. (Every one as a `gAMA`, on all 256 greys, 145 of them also on 4,352
  colours, and 103 as a profile's `curv`. 416/256 has a value on a tie between
  two, which isn't rounded as the others are, and is refused.)
- A `curv` table that ColorSync takes for sRGB's curve: sRGB's parametric
  curve, evaluated as type 3 is. A table counts as sRGB's when its linear
  interpolation stays near sRGB's curve everywhere. Tables of 256, 1024 and
  4096 entries within 4.78 (of 65535) were taken. A 64-entry table, 6.32
  away, and tables 8 or more away (a single entry included) weren't.
- Other tables aren't established, and are refused. ColorSync reads them
  one of two ways. A power-like table becomes a gamma it estimates from the
  table, evaluated on the input widened to 12 bits, `v12 = (257 * x + 8)
  >> 4` (`[0, 0.25, 1]` gives 2.0). Any
  other table is interpolated linearly at `min(v12, 4095) / 4096` (exact on
  the tables probed). Neither the estimate nor which tables count as
  power-like is established.
- `para` type 0: a gamma of 1.0 to 3.0, with the toe, except exactly 2.2
  (the 2.2 path).
- `para` type 3: in double precision, except BT.709's parameters as
  ITU-709 and ITU-2020 write them, taken as gamma 2.4. Parameters near
  BT.709's are taken the same way by a rule not established, and are
  refused. A curve within 4.78 of sRGB's everywhere, as a table is
  measured, is taken for sRGB's: Display P3's profile of 2015 (4.19 away;
  today's is 0.27) compiled 7,555 colours exactly as today's does, where
  its own parameters miss 26 of 1,555 colours of a corpus image by one.
  Curves 4.78 to 6.32 away are refused, as tables are. Other types aren't
  established.

With a different curve on each channel, ColorSync widens every channel's
input to 12 bits (`v12`): gamma 1.8 with its toe then
matches exactly on the widened input. An sRGB table on one of the channels
misses 4 of 256 there, so such profiles are refused.

### Wide gamut

Xcode adds the 16-bit rendition only for profiles CoreGraphics calls wide
gamut (`CGColorSpace.isWideGamutRGB`), and only for an image with colours
outside sRGB beyond a margin.

A profile is wide when its colorants' triangle in xy chromaticity has an
area of 0.13447 or more (1.2327 times sRGB's). The flip fell between 0.134467
and 0.134471 on every path tried: moving the red primary out, moving the
green primary out, and moving the colorants toward Display P3's or Adobe
RGB's. Moving the blue primary out never reached it. The curves and white
point don't count.
- Wide: Display P3, Adobe RGB, ITU-2020, ROMM, DCI-P3, ACEScg.
- Not wide: Generic RGB, ITU-709, sRGB, and the corpus's display profile.

Xcode follows the API at the flip: a saturated image with profiles just
either side of it got one rendition and two.

From a wide profile, Xcode adds the rendition when any channel of any
pixel, as the 16-bit rendition stores it (premultiplied, in 12-bit
encoded units, below), is -103 or less or 4110 or more. -102 and 4109
didn't, and -103 and 4110 did (Display P3, opaque pixels and translucent
ones), so the edges are exact. A transparent pixel never counts: a fully
transparent saturated red, or one at alpha 1 or 8, doesn't add it; at 64
it does. Opaque values can't fall between -90 and -103 (the encoding near 0
steps by about 13 there), which is why linear probes put the edge between
-0.00181 and -0.00189. No narrow profile probed added the rendition, though
RxExample's icon reaches -0.023 and 1.041 linear under its display profile,
and Generic RGB's primaries fall outside sRGB too.

### The 16-bit rendition

A second rendition of the image, keyed with display gamut (attribute 24)
1 where the 8-bit one has 0:
- **Pixels:** half floats, R, G, B, A, little-endian, extended sRGB.
  Each channel is the 12-bit encoded value of the conversion below, not
  clamped and mirrored for negatives: `e12 = sign(k) * round(enc(|k| /
  4096) * 4096)`, with `k = ((sum M q >> 15) + 1) >> 1`. Alpha is widened to
  12 bits, `A12 = (257 * a + 8) >> 4`. Colours are premultiplied in 12 bits,
  `round(e12 * A12 / 4096)` (halves up), and stored as the nearest half
  float of that over 4096 (ties to even); alpha as that of `A12 / 4096`.
  This equals ImageIO's image drawn into an extended-sRGB half-float
  `CGContext`, which equals Xcode's raw pixels. The model equals that
  drawing for all 16,777,216 colours of Display P3 and of Adobe RGB, and
  3,825 translucent values across alpha (from five colours).
- **Header:** pixel format `RGBW` (stored `WBGR`), colour space 4, 0x3ef
  eight bytes a pixel rounded up to 32. The MLEC body's second word and the
  `dmp2` header's fourth byte are 0x14.
- **`dmp2` modes:**
  - mode 1 below 8 pixels, the half floats as they are;
  - mode 3, the half floats compressed;
  - mode 2, lossy: each colour as `round(h * 512)` (halves away from zero),
    with R, G, B in the places B, G, R take at 8 bits, and the alpha plane
    the source's 8-bit alpha.

  The smallest wins, as at 8 bits; no palette was seen, even for four
  colours. Mode 2's strips are the 8-bit ones' (`7 w + 1` bytes a row: a
  1000 px image in strips of 299 rows).
- **Atlases:** small images are packed as at 8 bits, but the 16-bit
  renditions of colour images go in atlases of their own, per scale and
  opacity. They're named `ZZZZPackedAsset-{scale}.{opaque}.0-gamut1`, keyed
  with gamut 1, and their dimension1 is counted apart from the 8-bit
  atlases'. The links carry the gamut in the atlas's key.
- **Key format:** gamut comes after dimension1 when an image has the
  rendition. BITMAPKEYS tracks it as a mask (3 for both gamuts).

102 probe catalogs with the rendition were byte-identical against Xcode
27.0: single images (tiny to 1000x700, opaque and
translucent, Display P3, Adobe RGB, ROMM, ITU-2020, DCI-P3, ACEScg and
display profiles) and atlases (both gamuts, translucent and opaque, two
8-bit atlases with one 16-bit). Image stacks that would need the rendition
are refused, as are macOS catalogs (their key format isn't
established), images of more than 4 MiB as BGRA, and two 16-bit atlases'
order, which wasn't compared byte for byte. Images whose rows' predictor
ties (1 against 2 or 3 with identical residuals) are refused as at 8 bits;
Xcode breaks those either way (176 such rows in the probes), by a rule not
established.

An iOS app icon set's wide-gamut icons get the rendition too, beside each
8-bit one, keyed with gamut 1: an atlas of their own (`ZZZZPackedAsset-
<scale>.<opaque>.0-gamut1`) for each 8-bit atlas, laid out the same and
linked the same, and a 16-bit icon image for each icon stored on its own,
the 1024 pt App Store icon among them. Both are stored as the 8-bit icons
are, the half floats in rows of eight bytes a pixel rounded up to 32,
LZFSE-compressed in one stream or chunks as an 8-bit icon's bytes would
be, not as `dmp2`. The multi-size entries aren't repeated. Observed with
every iOS size, opaque and translucent, from Display P3 and from a profile
of its colorants and curves alone, and a corpus icon set. A set mixing
wide-gamut icons with sRGB, grey or macOS ones, icons packed with image
sets' images, and one stored on its own under 40 pixels (run-length
coded at 8 bits) are refused.

### Conversion

The conversion, for each channel of an 8-bit pixel `x`:

- 12-bit linear `q = round(L(x / 255) * 4096)`, with `L` the profile's
  curve: a parametric curve of type 3 in double precision, except that
  BT.709's parameters (ITU-709, ITU-2020) are taken as a pure gamma 2.4; a
  gamma has a toe, `L = max(x^g, x / 16)` (which matters from about 1.5
  on); a `curv` gamma of 461/256 is snapped to 1.8 (Generic RGB);
- `idx = clamp((sum M[r][c] * q_c) >> 15, 0, 8191)` with `M` the matrix
  to sRGB in units of 2^-16 (below);
- the output is `E[(idx + 1) >> 1]`, where the sRGB encoding `enc` is
  itself rounded to 12 bits: `E[k] = round(round(enc(k / 4096) * 4096) *
  255 / 4096)`.

`M` comes from the colorants alone (not the white point or curves; a
profile of our own with a profile's colorants and linear curves gives the
same matrix). Each row of the source colorants `S` (XYZ by R, G, B) is
scaled to sum as the same row of the sRGB profile's colorants `D` does,
so white maps to white, and `M = D^-1 * S'`, computed in double precision.
`M` is then an int16 matrix over a power of two: 2^14 while every entry is
under 2 in magnitude, else 2^13 (ROMM's 2.03), so its entries are
multiples of 4 or 8 units of 2^-16. Each entry rounds to the nearest.

That derivation gives every entry read back from CoreGraphics:
- Display P3, Adobe RGB, Generic RGB, ROMM, ITU-2020, DCI-P3 and ACEScg;
- a profile with diagonal colorants (every diagonal gives the same matrix);
- 40 profiles sweeping one colorant entry from 0 to 1.

The one exception is Adobe RGB's `M[1][0]`, which can't be read back: 0
and the derivation's -4 convert all 16,777,216 colours identically.

The float path gives those matrices exactly. With an extended-linear
32-bit float context, an 8-bit image's outputs are `round(M . q / 65536)
/ 4096`. Primary ramps and a few thousand random colours leave one
candidate per row, except rows near the identity.

The three parts were first measured: `E`'s 65 departures from
`round(enc(k / 4096) * 255)`, the matrices, and the curves' 12-bit tables.
The derivations above reproduce all of them, and tests check them against
the measured data.

A gamma of exactly 2.2 takes another path. That's a parametric 2.2 (its
s15Fixed16 value; the neighbouring values are ordinary gammas) or a
`curv` gamma of 563/256, as in Adobe RGB. It has no toe, and widens the
8-bit input to 12 bits first: `v12 = (257 * x + 8) >> 4`, then
`q = round((v12 / 4096)^2.2 * 4096)`. That reproduces the 12-bit table read
back for a parametric 2.2 profile of our own and for each of Adobe RGB's
channels, all 256 entries, and is no closer than 0.003 to a rounding
tie. A 16-bit image's float output is `x^2.2` to float precision; only the
8-bit path does this.

## Colour sets

A colour set's colours (iOS) are renditions keyed by appearance, scale 1,
the set's identifier, element 85 and part 217; the set's facet has element,
part and identifier. Each is a CSI with no size, scale or pixel format,
layout 1009, the set's name, TLVs 0x3ec (0 and opacity 0.0) and 0x3ee 1,
and a payload of `RLOC`, version 1, the colour space's code, the
component count and the components as doubles.

- **Colour spaces:** sRGB 1, `gray-gamma-22` 2, Display P3 3 (also when
  no space is named), `extended-srgb` 4, `extended-linear-srgb` 5 and
  `extended-gray` 6. The grey ones have white and alpha.
- **Components** are read as text:
  - with a decimal point, as a single-precision float ("0.333" is
    0.3330000042915344);
  - `0x` and hex digits, over 16^n - 1 ("0x33" is 0.2, "0x1FF" 511/4095);
  - otherwise the leading integer over 255, alpha included ("1" is 1/255,
    "1e-1" too, "256" is 256/255).

  A component written as a number, not as text, is the value itself, whole or
  not, in single precision (1 is 1.0, 0.1 is 0.10000000149011612; 34 probes,
  `color-numbers`).

  Leading spaces are skipped and nothing is clamped (1.5 and -0.25 stay).
- **Appearances:** none 0 (`UIAppearanceAny`), dark 1 (`UIAppearanceDark`),
  high contrast 2 (`UIAppearanceHighContrastAny`), dark and high contrast 3
  (`UIAppearanceHighContrastDark`), light 4 (`UIAppearanceLight`), and light
  and high contrast 5 (`UIAppearanceHighContrastLight`). The catalog's
  APPEARANCEKEYS lists Any and those used, by name.
- **Xcode's own output varies:** it allocates the appearance table's name and
  value blocks in a different order on each run (six runs of one catalog gave
  six orders), so a catalog with appearances has no one Xcode output. This
  actool allocates them by name, an order Xcode also produced; that run's
  output and this actool's were byte-identical. Other runs differ only in
  where those blocks lie.

Colours take bitmap keys as images do, in the order of the identifier
table under Packed images; 54 of 54 random catalogs of 2 to 39 colour sets
were byte-identical with it (25 of 54 like them had identifiers sharing a
bucket, which the earlier model refused).

For iOS built for both iPhone and iPad, iPhone, iPad and CarPlay colours
keep their idioms beside universal ones (each appearance's of each idiom a
rendition) and watch, Mac, TV and visionOS colours are left out, as image
sets' are (40 random catalogs of one to four sets of one to five idioms
and appearances; a corpus catalog; `tests/actool_catalog/cases/
colour-idioms`). Refused: idioms other than universal for iOS built for
one device only (Xcode thins them by target device: an iPhone build kept
iphone and car and dropped universal), and keys not above. For macOS, see macOS catalogs. In the 350-catalog comparison 13 more catalogs matched:
8 byte-identical and 5 matching but for the appearance blocks' order.

A colour may refer to a system colour (`"reference"`, with platform
universal or ios, or osx, which Xcode compiles for iOS the same way, one
probe): its rendition holds the colour as Xcode resolves it for
the appearance (a table of the 39 it knows, from one probe of each in each
appearance; light is resolved as dark and high-contrast light as
high-contrast dark, all 39 checked), with a reference flag (1) in the byte
after the space's code, then `RLOC`, version 1, the name's length and the
name. Names Xcode doesn't know (`whiteColor`) resolve to a placeholder
colour; they are refused (ten probes).

What a name resolves to also depends on the platform built for and, in some
cases, on the reference's own platform. The table
(`crates/actool/data/system_colors.txt`) has a row per platform (iOS, macOS,
tvOS, visionOS), reference platform and name, from one probe of each in all six
appearances. The Mac's accent colour, highlight colour and dark mode change none
of the values (702 of each of six catalogs, compiled under each setting).
Before the table, this actool used iOS's values on every platform
(`tests/actool_catalog/cases/SD005`).

## Image sets

For iOS, an image set's PNG images (universal idiom, at 1x, 2x or 3x, or no
scale meaning 1x) are each a rendition keyed by scale, the set's identifier
(the name hashed as for app icons), element 85 and part 181, with a facet of
the same element, part and identifier. Each is a `dmp2` image (above),
layout 12, named after its file: TLVs 0x3e9 (1, 0, 0, width, height), 0x3eb
(1, 0, 0, 0, 0, width, height), the composition, 0x3ee 1 and 0x3ef the
bytes per row rounded up to 32 (240 is 256). Its CSI flags are the
rendering intent: 16 automatic (no property), 8 template, 0 original. Xcode
also takes `template-rendering-intent` from the image set's `info`. The
key format is the app icons' without `dimension2` when nothing uses it.

An image whose every pixel is grey once premultiplied (R = G = B, whatever
its PNG's colour type: a transparent red pixel in a grey image, or (10, 12,
11) at alpha 1, keeps it grey; (200, 0, 0) at alpha 1 doesn't) is stored as
GA8: pixel format ` 8AG`, colour space 2, a greyscale
`dmp2` payload, and bytes per row of one a pixel when opaque and four
otherwise, rounded up to 32.

Images small enough to pack (18,050 px² per scale factor, as for icons)
are packed per scale, translucent colour, translucent grey, opaque colour
and opaque grey images each in atlases of their own, as icons are packed (largest area first, equal areas by identifier,
twelve probes of equal-area shapes): an atlas is a `dmp2` image (layout
1004, flags 0, keyed element 9, part 181, scale and, from the second at a
scale on, dimension1 its index) named `ZZZZPackedAsset-{scale}.{opaque}.{grey}-gamut0`
and flagged opaque as its group is, whatever its padding (an opaque grey
atlas's padding is opaque too: alpha 255, grey 0); each image is a
layout 1003 link to it flagged with its rendering intent. A group's only
packable image is stored on its own. Atlases are filled next-fit (refused
where the next image would fit in the closed atlas, see above), one
closed once its area reaches the cap and the next taking the following
dimension1 (and the same name), even for a single image. The key format
has dimension1 only when an atlas uses it.

The dimension1 of a scale's atlases runs through the four groups in that
order. Within a group it follows the atlases' places as decimal strings: with
eleven, `0, 1, 10, 2, ..., 9`. Counting all groups
together gave 10 of 14 random catalogs the wrong numbers; group by group all 14
are Xcode's (`tests/actool_catalog/cases/SD001`).

A rendition's name field holds at most 127 bytes of the name and a zero, cut
wherever that falls, in the middle of a character too (34 names of 118 to 140
bytes; `SD008`).

An image may be for an appearance, as a colour set's colour is (luminosity
light or dark, high contrast, or both): its rendition's key has that
appearance's value, and the catalog's appearance table its name. Each
appearance has atlases of its own at each scale, with the same names, keyed
by the appearance too. A link to one names its key by attribute but with the
appearance last, after the scale (seven synthetic probes and four of real
images, dark and high contrast at each scale; byte-identical or equivalent but
for the appearance blocks' order; more atlases for one: *Packed images*).

With both `--target-device iphone` and `ipad`, an image may be for the
iPhone, iPad or CarPlay idiom: its key has idiom 1, 2 or 4 (none for
universal), and each idiom has atlases of its own, keyed by it, the link
naming its key in attribute order, numbered by `dimension1` in turn as the
universal ones are: three and four for one idiom and scale (opaque,
translucent and grey) in seven random catalogs, and an iPhone icon set's
two atlases after iPhone image sets' grey one in a corpus catalog. Watch,
Mac, TV and vision images are left out, and so are iPad images at 3x and
CarPlay ones at 1x, scales those devices don't have (a set of nothing else
has no facet, a catalog of nothing else compiles to nothing): each
compiled beside a universal 2x image gave the same output as without it,
every other idiom and scale didn't, and seven visionOS test catalogs built
for iOS were the same without their vision images. Other idioms and device
idioms with other target devices are refused (13 probes).

Folders are scanned for image sets: a folder's assets are named as at the
top, or with its name and a slash before theirs when its `Contents.json`
says `provides-namespace` (nested ones too: `Buttons/Small/dot`); the
identifier is the hash of that full name. Other assets in folders, and
other folder properties, are refused. Image sets named alike, in two
catalogs or in folders without a namespace, compile to one, each warned of
as "The image set name "X" is used by multiple image sets." (an allowed
warning). Which one Xcode keeps follows no order of their paths: not the
catalogs' order on the command line, not depth first or by depth, and not
bytewise or case-insensitively by path (17 probes). It is likely the file
system's own enumeration. So image sets named alike compile only when their
files are identical, which makes the choice irrelevant (three probes and a
corpus app's catalogs); otherwise they're refused, as are colour and data
sets named alike (not probed). Files that aren't assets (a README,
with or without an extension, at the top or in a folder) are ignored
(three probes). So are image, colour and data sets without a
`Contents.json` (three probes; an app icon set without one is an empty set,
compiling to nothing even when `--app-icon` names it, one probe) and,
without a word, an image or icon whose file is missing (five probes:
an icon set of only missing files compiles to nothing; one whose 1024 px
image is missing but whose dark and tinted ones aren't is refused). An
iPhone or iPad icon image of another size than its slot's (120x121 for
40 pt @3x, say) is left out without a word too: the output is the same as
without its entry (five probes: larger and smaller images, a size's only
image, the 60 pt @3x image the iPhone XR's icon is made from, and the iPad
bundle icon's; rules_apple's `app_icons_ios_with_bad_size`). Other idioms'
are refused, as is a single-size icon's 1024 px image of another size.

A universal image is left out where the iPhone, the iPad and CarPlay all have
one of their own at its scale, for its appearance and language direction (two
random catalogs, and `all-devices-images`); two of the three leave it.

`preserves-vector-representation` on a set of PNGs or JPEGs adds 256 to the
flags of its images, stored or linked, and changes nothing else (58 probes,
`preserves-without-vectors`).

A colour set may share its name with an image set or a data set: both keep
their renditions, and the name leads to the image or the data, whichever comes
first (12 catalogs, `SD010`). An app that looks the image up by name finds it. Other
kinds named alike are refused.

Refused: vector images (SVG, PDF) with more in them than this actool is
known to draw as Xcode does, unless relaxed ([Vector
images](#vector-images)), other properties, and image sets on other
platforms. 90 random catalogs of one to four image sets (opaque,
translucent, single-colour, tiled and noisy images, 20 to 420 px, with and
without an app icon, simulator and device, deployment targets 13 to 18,
with and without `--compress-pngs`) and six images of over 4 MiB were
byte-identical.

### Language directions

An image's `language-direction` is attribute 4 of its key: 4 for
`right-to-left`, 5 for `left-to-right` (182 probes on five platforms).

- **When it is used:** only when every entry of the set names a direction;
  one without makes them all images for any direction, keyed as if none named
  one. Two at one scale, for one appearance and idiom, are then two images for
  one place. Xcode takes either: of plain and left-to-right images at 1x, 2x
  and 3x it stored the plain one at 1x and 2x and the other at 3x. Refused.
- **Images for one direction alone** have 64 added to their flags, and so has
  a vector image's Vector rendition (4 becomes 68).
- **Which entries count:** those without a file too, but only of a device the
  platform's catalogs know, at a scale the device has, or none:

  | Device | Its scales | Counts for |
  | --- | --- | --- |
  | `universal`, `iphone` | 1x, 2x, 3x | every platform |
  | `ipad`, `mac` | 1x, 2x | every platform |
  | `car` | 2x, 3x | iOS |
  | `watch` | 2x | iOS and watchOS, without an appearance |
  | `tv` | 1x, 2x | tvOS |
  | `vision` | 2x | visionOS, but for light and dark |

  A `watch` entry of an unknown `screen-width` doesn't count, nor does one
  with a direction Xcode doesn't know, which it leaves out with a warning.
  (1,249 probes: a right-to-left image beside one other entry, of each
  device, scale and appearance, with a file and without, for no direction,
  the other one and an unknown one.)
- **A device's own image** takes the place of the universal one of its scale,
  appearance and named direction, also where the set isn't keyed by direction.
- **In atlases** both directions' images pack together, equal areas
  right-to-left first, then by identifier, a sprite atlas's too. A sprite
  atlas lists its images by direction (none, right-to-left, left-to-right),
  then by identifier, whatever their sizes (60 random atlases of images that
  trim to unlike areas).
- **The key format** has the attribute before the identifier: after every
  other attribute on iOS, after the size on macOS. (Every catalog of
  `tests/actool_catalog` and `tests/actool_vector` with such sets added: icons,
  symbols, wide-gamut images, image stacks and second atlases.)
- **BITMAPKEYS** has a mask of the directions used, as of scales and idioms.

`tests/actool_catalog/cases/directions` has a set of each kind.

### Resizable images

An image's `resizing` (three parts across or down, or nine) crops it to
its caps and centre: the columns of the left cap and the centre's width
after it, then those of the right cap; the rows likewise. Cap insets and
the centre's size are in pixels. The rendition's 0x3e9 TLV then lists
slices in place of the whole image. Three parts across go left to right,
three down from the top, and nine by rows from the top, each row left to
right. Each slice is x, y counted from the bottom, width and height. The
layout is 20 for three parts across, 23 down and 30 for nine, one more
when the centre stretches rather than tiles; the metrics have the
cropped size. A resizable image is packed into an atlas by its cropped
size as any other, its link carrying the slices and, in its `KLNI`, its
layout in place of 12 (16 probes, grey and colour, and Chrome's tab strip catalog, with a
dark appearance). Whether it is opaque and whether it is grey, which say how
it is stored and which atlas it is packed in, is the whole image's, not that
of the parts kept: a grey image with a coloured pixel cut out is stored in
colour (48 probes, iOS and watchOS). Resizable JPEGs and wide-gamut images, other keys and
caps that don't fit are refused.

Where a set's images are resized by unlike modes, or only some are, Xcode
gives them all the layout of one of them and leaves others uncut (294 probes
of two and three images). Which one isn't known: refused.

### JPEG images

A JPEG in an image set is stored as a file, not decoded: a rendition keyed
as a PNG's, layout 12, pixel format `JPEG`, no width, height or colour
space in its header, the same TLVs as a `dmp2` image but 0x3ef, and the
JPEG as a `RAWD` payload (version 0, length, bytes). JPEGs are never packed
into atlases, whatever their size. Xcode keeps the file byte for byte when
it holds JFIF, tables, frames (baseline or progressive), a restart
interval, the scan and the standard 3,144-byte sRGB IEC61966-2.1 profile,
and drops comments (seven probes, and all 24 of the corpus's JPEGs that hold no more).

Everything before the first table is metadata, which Xcode has ImageIO write
again. The rules below come from Xcode 27.2's outputs for about 180,000 JPEGs of
our own: some 50,000 made to settle one question each, and random ones with
Exif in both byte orders and any layout, XMP, Photoshop resources, thumbnails,
GPS, colour profiles and damaged segments. `src/jpeg.rs` follows them, and
refuses what they don't settle.

In random sets drawn after the code was final, and compared once, none of 20,000
differed without an error: 9,014 are Xcode's bytes, and 10,986 refused. Of the
47,000 drawn before, seven did, each since fixed or refused, so rarer cases can
remain. Most of the 20,000 have only a few dates and texts each, so that Exif,
XMP and the IPTC record often say the same, as they do in real files. Of the 279
JPEGs of the surveyed catalogs that Xcode stores as JPEGs, 278 are the same
bytes and one is refused.

**Segments.** Written by marker, those of one marker in the file's order: APP0,
Exif, APP2, APP10, Photoshop's (APP13), APP14, then the tables and everything
after them as they are.

- Kept byte for byte: APP0, APP10 and APP14 of any content, and APP2 with a NUL in
  it (every colour profile, whole or not, and `MPF`). An APP0 of 16 bytes is
  replaced by another, and refused.
- Dropped: comments, APP2 without a NUL, APP3 to APP9, APP11, APP12, APP15 and
  APP1 that is neither Exif nor XMP.
- Refused: a second Exif, XMP or Photoshop segment (Xcode merges some and keeps
  the last of others), an APP13 that isn't Photoshop's, extended XMP, XMP under
  another version's header, and metadata after the first table.

**Exif** is written big-endian, the main IFD at 8, its entries by tag and its
values after them, each padded to an even length, then the Exif IFD and the
thumbnail's the same way.

- *Entries.* All 65,536 numbers were tried in both IFDs, as a SHORT and as a text.
  Those in `main_kind` and `exif_kind` are kept, the others dropped, with the
  maker's note and the interoperability IFD. An IFD of 255 entries or more is
  ignored by ImageIO, and refused here.
- *Texts* are kept up to their first NUL. One of only blanks counts as missing,
  but not as description, artist or copyright. An empty one of these three
  keeps XMP's out. The sound file's name needs 13 bytes, the image's ID 33, an
  offset time 7 and a date 20, or they are dropped.
- *Fractions* become their value and a fraction again: the first convergent of
  the value's continued fraction within 1e-9 of it, relatively, with exact
  remainders and rounded quotients (26,314 of 26,314). `72/0` becomes `0/1`.
- *User comments* are kept with an `ASCII` character code and a text, blanks too;
  without one of them they are dropped. Other codes are refused.
- *GPS* is dropped. But of its time and date, one without the other is kept
  beside another entry, so that is refused. A time far out of range counts as
  none: an hour of 25 and a minute or second of 61 didn't, a minute of 12,574 did.
  Beyond the first three it is refused.
- *Orientation.* Another number than 1 to 8 is written as 1. The rendition's
  0x3ee TLV has the main IFD's, or the thumbnail's when that isn't one of the
  eight.
- *Description, software, date and artist* are kept only beside another entry of
  the main IFD than these and the copyright. A compression counts, though it is
  dropped, and so do XMP's `tiff:` properties without an effect.

**XMP** is dropped, but some of its properties fill in entries the Exif lacks.
479 names from the public specifications (XMP, Exif, IPTC and the applications')
were each tried in eight forms, as texts, numbers, dates, lists and structures.
`ENTRIES` and `TEXTS` in the source have those with an effect, `DROPPED` those
without. Others are refused, as are values of a form that wasn't tried. What
follows the packet's `x:xmpmeta` doesn't matter (34 tried). Before it, after
anything but instructions, comments, blanks and NULs, Xcode reads none of the
XMP; that is refused. Of two properties for one entry, `xmp:CreatorTool`,
`xmp:ModifyDate`, `xmp:CreateDate`, `photoshop:DateCreated` and the `dc:` ones
go first. A date's fraction of a second goes to the entry for it, also when the
Exif has the same date without one.

**Photoshop's resources** are dropped without an IPTC record, unless XMP or Exif
have something to put in one.

- The record is written as character set UTF-8, version 2 and its datasets. 39 of
  the 255 of the second part come through; the others are refused.
- XMP's texts and dates replace the record's, and the Exif's own description,
  artist, copyright and dates replace both, but for a headline, which stays. The
  record's dates, byline, copyright and caption also go to the Exif.
- A date of the Exif's that is the record's as well, to the second, gives way to
  XMP's.
- An artist in the Exif is split at `; ` into bylines, empty ones left out, and
  the record's bylines are one artist, joined the same way. The genre, subject
  codes, supplemental categories, job title and caption writer are split too, and
  refused with a `; `.
- A text in the record ends at a NUL; refused.
- The digest is computed again. If it was another record's, XMP's texts and
  dates count for nothing, and the record's own go before the Exif's. That is
  refused, unless both say the same.
- The padding of a record of odd length comes last of all.
- A record that is empty, or ends the resources with at most eight bytes, stays
  as it is, and a new one is added at the end.
- Two datasets or fewer are written. The order of more is that of a dictionary
  of ImageIO's, which isn't reproduced: three or more are refused, and pairs
  other than four.

### Vector images

Xcode 27.2, 58 probes of PDF and SVG image sets on iOS and macOS, plus 15
of packing, appearances and rendering intents beside PNG images:

- **No case keeps only the vector.** Each image is stored as a Vector
  rendition (layout 9, flags 4, no size or scale, named after the file,
  pixel format `PDF ` or `SVG `, the composition and 0x3ee TLVs, `DWAR`, a
  flag and the length). It is also drawn into a bitmap at each of the
  platform's scales (1x to 3x on iOS, 1x and 2x on macOS), its size in
  points times the scale:
  - a PDF's sides rounded to the nearest, halves up;
  - an SVG's rounded up, with the bitmap's slice (its 0x3e9 TLV) rounded to
    the nearest, from its top-left corner, so 10.05 points makes an
    11-pixel bitmap with a 10-pixel slice;
  - an SVG under a point wide is drawn as wide as its content, which isn't
    reproduced (fourteen probes, 0.6 to 170.05 points).
- **The bitmaps are a PNG's in all but their flags.** They are packed
  into atlases by the same rules, stored as GA8 for a grey drawing, and
  stored opaque when every pixel is, but only alone: they pack with the
  translucent images, opaque or not (15 probes). Their flags are the rendering
  intent's plus 4, and plus 256 when the set preserves the vector
  representation.
- **The Vector rendition's key:** part 181 without a scale; with
  `preserves-vector-representation`, part 42 at scale 1. It takes the
  image's appearance, as the bitmaps do.
- **An SVG** is stored as it is, LZFSE-compressed (flag 1) when that is
  smaller, as an Icon Composer document's SVG layers are.
- **A PDF** is written again through CoreGraphics (flag 0): PDF 1.3, its
  colours in an ICC-based sRGB space, its drawing re-serialized and
  compressed. The document's own ID is kept, or zeros written for none; its
  Info keeps the producer and the creation date alone.
- **A single image without a scale, or at 1x,** is drawn at every scale.
  Images one per scale are drawn otherwise:
  - a PDF at its own size;
  - an SVG at its size times the scale again, its slice covering its
    size;
  - with only the highest scale's file kept as the vector.

### Exact PDFs

Xcode doesn't store a vector set's PDF: it draws the page into a new one
with CoreGraphics. macOS does the same for a caller of its public API
(`CGPDFContextCreate`, `CGContextDrawPDFPage`): its content, box and states
were Xcode's for all 750 of our own pages compared, so the rules below are
fitted to its output, and checked against Xcode's. `src/pdf.rs` replays a page
of paths (`m l c v y h re`), fills, strokes, clips (`W W*`), colours (`g rg k`,
their stroking forms and `cs sc` in Device and ICC spaces), line state (`w J j M
d`, or an ExtGState's), transforms (`cm q Q`) and constant alpha (`gs` with `ca`
and `CA`), forms, transparency groups, soft masks, gradients
([below](#gradients-in-pdfs)) and images ([below](#images-in-pdfs)), and writes what CoreGraphics writes for them. On about 30,000 random pages of ours without
groups, crowded with the numbers that fall between two last digits, none
differed; nor did one of the 43,619 accepted of 49,000 pages with nested forms,
groups and masks, once Xcode had shown a rule for line breaks that the first
comparison had passed over ([below](#groups-and-soft-masks-in-pdfs)). Of the 4,697 PDFs
in the image sets of 30 open-source apps 4,426 are stored and 271 refused, 83 of them
for text and 75 for a JPEG.

- **Numbers written** (160,000 numbers): 0 under 1e-6; within 1e-6 of an
  integer, that integer; from 1 up, 7 significant digits without trailing
  zeros; under 1, the fewest decimals, from the first significant digit's up to
  9, at which the value is within 1e-5 of a whole number of their unit, zeros
  kept (`0.0999999999` is `0.10`), else 7 significant digits, zeros kept
  (`0.6939910`). A tie goes by the double's exact value, then to the even digit.
  1e8 and more is refused.
- **Numbers read:** one of up to eight digits, zeros after the point counted,
  that a space or the end of a line follows is a whole number times a power of ten
  (`42.083195` is 42083195 times 1e-6); any other is the nearest double, so before
  a tab, a `]`, a `%` or a `/` too (3,000 numbers for each). The two can lie on
  either side of a tie. The media box is read the same way.
- **Matrices and points** are multiplied in a set order, which shows in the
  last digit of such numbers: `x' = fma(a, x, c·y) + e`. A lone rectangle keeps
  a corner and two sides: the sides are scaled by themselves, not taken between
  corners. So does the first of a path; the others are taken by their corners.
  A stroke's path goes under the transform and back by its inverse
  (`CGAffineTransformInvert`'s); a clip's goes back and under it once more; `v`
  starts from the current point solved back. A transform that flattens is
  refused.
- **States:** a colour space chosen by `cs` alone is painted opaque, whatever
  `ca` said, until a colour or an alpha is set. Whether strokes are adjusted (`SA`)
  is written once a stroke has it. `ri` is written where it changes, an unknown
  intent as the default. A colour's components are clamped to 0 to 1. An empty dash
  is `[] 0 d`. The overprint mode (`OPM`) is written last, but before a soft mask,
  and before a group or an `sh` the order is the alpha, the mode, the mask. Marked content, `i`
  and the ExtGState entries with no effect here (`op false`, `AIS`, `BM /Normal`,
  `SMask /None`) are dropped.
- **Alphas** are written to four decimals, `floor(x · 10⁴ + 0.5)`, where `x` is
  the digits as a whole number times a power of ten. So halves go up, but for
  some written with zeros behind the fifth decimal (3,000 alphas); this actool
  doesn't see those zeros, and refuses the halves they would change. Alphas
  written alike share one state.
- **Clips:** one made again after a restore is written again, though equal.
  Rectangles apart leave an empty one, `0 0 0 0 re`.
- **Moves:** the last of several counts; a `re` takes the place of one before it,
  but is then written as lines.
- **A long stroke:** one subpath of lines alone, of more than 256 points, is
  stroked 127 lines at a time.
- **Colour spaces:** RGB and grey are written in ICC spaces, the Mac's sRGB and
  Generic Gray Gamma 2.2 profiles, which the SDK archive carries
  (`usr/share/colorsync`, from `tools/package-sdks.sh` on the Mac that
  packages it); without them the PDF is stored as it is. CMYK stays
  DeviceCMYK. An ICC-based space keeps its own profile where that has no ID
  (bytes 84 to 99). The common sRGB of 1998 and the Generic Gray are written as
  the Mac's; the ICC's sRGB2014 is kept, with its ID (its
  colours draw as sRGB's, but not under the absolute intent, so only the default
  one is drawn); Display P3 is written
  without one. Another profile with an ID is refused: CoreGraphics keeps a right
  one and drops a wrong one. `DefaultRGB` and `DefaultGray` take the place of
  the Device spaces.
- **The file's ID** is kept where it is two strings of 16 bytes and the file has
  an Info, though an empty one; zeros are written otherwise. Only the last trailer
  counts (234 files of ours; 2,800 of the apps' have shorter ones).
- **The Info** keeps the producer and the creation date, in UTC, written as the
  modification date too. An offset without its last `'`, as Cairo writes it,
  doesn't count; a modification date alone is dropped.
- Streams are zlib at level 1 (memLevel 8), as this actool's PNGs are.
- **A miter limit under 1** is ignored: the one before it stays.
- **A form that isn't a group** isn't kept: its content is written in its
  place, under its matrix and a clip to its box.
- **A group** is a form of its own, always `/I true /K false` whatever the page
  says, and always painted under a clip. Its box is that of what it paints (with
  a stroke's width, or half of it times the miter limit for mitered joins, all
  round), cut to what the clips around it leave, taken out to whole points; what
  lies beside it is left out, and so is an empty group. Its colour space is the
  one it names, or that of the group around it, or else the Mac's Generic RGB, for
  which a second copy of the profile is written. A file with a group is
  `/Version /1.4` in its catalog.
- **A soft mask** is an ExtGState of its own each time one is set, and `/SMask
  /None` where it ends. Its form has the box the page gives it, cut to the page.
  A luminosity mask keeps its colour space and backdrop, an alpha mask is
  `/DeviceGray`; a transfer function follows as an object of its own. Its
  dictionary breaks lines at column 73 as others do, but a line that begins with
  `/Matrix` at 74, and one that ends in `/Transparency` right at 73 keeps a space
  before the break (all of 15,974 random dictionaries).
- **A blend mode** is an ExtGState of its own, `/BM /Multiply`, after the alpha's and the
  soft mask's, and `/BM /Normal` where it ends. A page with anything blended on it, and not
  only inside its groups, is one group: the content is `q Q q /Fm1 Do Q`, and the form has
  the page as a group's is above, in Generic RGB, under a clip to the page. Refused: such a
  page of other than whole points (the one there is had its clip rounded out to 48 by 48),
  and one that names a mode in its resources but doesn't paint with it itself (Xcode made a
  group of each of the 17 there are).
- **The objects' order:** the content, page and resources; each form with its
  resources, those in it last; then the states and colour spaces the page's streams
  use, in the order they were first used; then the masks, and theirs. A number kept
  for an object that isn't written then has a line of its own in the file's table, at 0.
- **Generic RGB** comes from the SDK archive like the other two profiles
  (`generic_rgb.icc`). An archive packaged before `tools/package-sdks.sh` copied it
  lacks it: such a PDF is then refused with an error that names the profile, and
  everything else compiles as before.
- Refused (stored as it is): text, images but those of "Images in PDFs", tiling patterns, other shadings than
  axial and radial ones, blend modes but [Multiply and Overlay](#blend-modes-in-pdfs), a page not at the origin or with a crop box, rotation or user unit of its own, and
  more than one page. Of forms and masks: a mask in a form that is itself moved; a
  group whose box has a digit that hangs on a double's last bit, or ends all but on
  a whole point under a turn; and in a group, `Q` back from a clip that cut nothing
  off (3 of some 30 such pages were written another way, for a reason not found), and a clip that
  leaves the same box as the one before it (Xcode wrote it again in 2 of 16 such pages; until
  2026-12-29 this actool always did, without a warning).
- Known, and stored without a warning: in one page of ours a group's box is a digit off,
  2.006998 for Xcode's 2.006999. That side is a curve's that turns back just before it ends
  level, 0.000002 points beyond its end. Seven such curves in the apps' PDFs, 0.000001 to
  0.00001 beyond, are Xcode's.
- A closed path of four lines, with or without a fifth back to its start, is
  written as `x y w h re` when it is exactly an upright rectangle, begun at any
  corner either way round, under any upright transform, mirrored or not. So is a
  `re` of negative width or height; a plain `re` under a mirroring transform is
  four lines. Not closed with `h`, with another corner along a side, with no area
  or 1e-7 off, it stays lines. The same holds for `f*`, strokes and clips
  (1,100 pages).

### Vector images' bitmaps

**What strict means here:** Xcode's bytes, or a warning, or refused. Known
exceptions without a warning are 5 pixels in 8,414 bitmaps of real PDFs ("Real
icons" below), the rare ones in the table, and single pixels a level off where a shape
goes through a clip or a soft mask in a PDF: 7 of 5,236 bitmaps of random pages made of
clips one after another, 3 of 5,640 of shapes and gradients through masks, and 3 of
15,037 of gradients without a mask, each compared with CoreGraphics' own drawing of the
page through its public API. Every warning says "may differ from
Xcode's", by how much, and names the file: a rectangle's foot, edges on each other, a cut in
doubt, and two kinds of symbols.
`--config=strict_actool_vector` refuses all of these instead.

**Every refused asset is listed**, since 2026-12-29: strict mode goes through all of a
catalog's assets and gives a line for each it refuses, sorted by path, and their number at
the end; before, it stopped at the first. A set refused for several files has one line, for
the first of them. Small images are packed, and an app icon's sizes stored, only once
nothing is refused on its own: what is wrong there comes after the rest is put right. Of
the survey's 67 refused catalogs, 747 assets, 63 compile once the assets listed are taken
out, all in one go; in the other four one of those is the app icon itself, without which the build fails.

**Relaxed, each image drawn here is named.** With `--config=relax_actool_vector` (and
`relaxed`) an image or symbol that strict mode refuses for its drawing compiles with a
warning, one for all its bitmaps. It gives no size for the difference, which isn't known:
of 606 refused image sets of the survey compared that way 60 were Xcode's, 24 at most 10
levels off, 101 at most 50 and 421 more. Those strict mode warns of are warned of there too.

The 229 asset catalogs of 30 open-source apps, compiled by Xcode 27.2 and by this
actool (the survey of 2026-12-25), before and after a cut in doubt was warned of
rather than refused, with gradients in PDFs, with images in them, and with clip paths in SVGs:

| | Refused | Compiled with a warning | of which differ | Compiled without one | of which differ silently |
| --- | --- | --- | --- | --- | --- |
| before | 133 | 4 | 0 | 92 | 0 |
| after | 128 | 9 | 1 | 92 | 0 |
| gradients in PDFs | 125 | 9 | 1 | 95 | 0 |
| images in PDFs | 122 | 10 | 1 | 97 | 0 |
| clip paths in SVGs | 118 | 10 | 1 | 101 | 0 |
| watchOS (its 13 catalogs alone compiled again) | 110 | 10 | 1 | 109 | 0 |
| gradients in SVGs to the last bit, and near-level edges warned of | 103 | 12 | 1 | 114 | 0 |
| JPEGs in PDFs and gradients through a clip in SVGs (of 2026-12-29, with all between) | 77 | 20 | 2 | 132 | 0 |

An app counts as compiled strictly only without a refusal and without a warning.

Why the 122 after images in PDFs were refused. A catalog compiles only when all its causes are gone, so
"added" is how many more would compile if the causes were solved in the table's
order. Those are estimates: a cause can hide another, and what then compiles can
still differ from Xcode's.

| Cause | Catalogs with it | Added (estimate) |
| --- | --- | --- |
| watchOS as the platform (since compiled: 8 of the 13; two alone would have with the platform) | 13 | 8 |
| a gradient with a pixel too close to call | 22 | 6 |
| clip paths in SVGs | 20 | 7 |
| PNGs with other colour profiles or sample depths | 12 | 6 |
| symbols from another template than the SF Symbols app's | 5 | 5 |
| JPEGs in PDFs | 18 | 2 |

Left refused in PDFs, with the number of the survey's image sets that each stops from
being stored: text (`BT` 63, `TL` 12), JPEGs (54; most since [stored](#jpegs-in-pdfs)), a group whose box is on a tie between
two digits (33), blend modes (18), layer styles (7), and images' `ImageName` (4) and
`Intent` (3). Drawing stops others, among them those in colours other than sRGB and grey
(225 PDFs in 9 catalogs; since drawn, 193 of 205 image sets), groups in another colour space (122 in 12), and images cut so
that rows are hidden by sixteens (drawn since, below).

**What is compiled strictly.** A vector image compiles without a config when
everything in it is of a kind measured against CoreGraphics' or Xcode's own
drawing, and, for a PDF, when its page is one this actool writes again as
CoreGraphics does ("Exact PDFs"). That is a rule about kinds, not a proof for
each image: a rare one may still have a pixel one level off (a byte of
coverage), and compiles strictly all the same. An image with a pixel that hangs
on where a row is cut, in a place where that isn't certain, compiles with a warning
("Fills" below). The rates measured, of those accepted:

| Drawing | Pixels off by one |
| --- | --- |
| random edges, clipped wedges, rectangles | none |
| random triangles, polygons and rounded shapes | none of 160,000 |
| polygons over the canvas' top or bottom | 1 of 180,000 |
| polygons over any side, or beside the canvas | none of 40,000 |
| polygons through polygons, both over any side | none of 32,000 |
| rectangles through rectangles | none of 12,000 |
| boxes over the sides, also with round corners, points along their sides or a second outline | none of 32,000 |
| nested clips, and clips one after another | none of 35,000 |
| strokes through a clip, often the stroked path itself | none of 5,000 |
| curved shapes over the top or bottom | none of 6,000 |
| curves exactly on the limit for halving them | none of 11,942 |
| polygons on a coarse grid | 3 of 40,000 |
| polygons folding back along nearly level or vertical edges | 24 of 80,000 |
| strokes' outlines | 8 of 160,000 (836 refused) |
| shapes made to have edges cross or touch at one place, warned of | 59 of 5,456 |
| symbols' glyphs, unclipped | 5 of 1,257,451 pixels |

Of a fresh set of random SVGs, compiled by Xcode 27.2, strict mode accepts 1,795
(1,097 strokes, and 698 fills of lines and curves, many past the top or bottom),
and all have Xcode's bytes. It refuses three more over a pixel in doubt.

An untouched check of all of it: 1,500 random images, two thirds gradients and
a third plain, turned, skewed, mirrored, cut by the canvas and on canvases that
end inside a pixel, generated and compiled by Xcode 27.2 once the rules were
fixed, and compared once. Strict mode accepts 777 (408 gradients, 369 plain),
and all have Xcode's bytes. Three such sets before it found 7 of 279, 2 of 387
and 3 of 767 wrong, and each led to a rule or a refusal here.

**Real icons are harder than random shapes.** Each of the app survey's PDFs up to
400 points a side was drawn at 1x, 2x and 3x and compared with CoreGraphics'
drawing of the file: 11,118 bitmaps, of which strict mode is sure of 8,414.
Of those 29, of 24 files, are a level (1/255) off in 1 to 7 edge pixels. They are
outlined strokes with several parts on or nearly on each other's edges. Strict
mode warns about 24 of the 29 (a pixel that hangs on "edges on each other",
below; it warns about 61 right ones too). The other 5 are off without a warning,
in one pixel each.

Another 187 bitmaps, of 117 files, have a pixel that hangs on a cut in doubt
("Fills" below). Strict mode compiles them and warns: 152 are right, and 35 are a
level off in up to 13 pixels.

So what holds is: **no silent difference in the survey's catalogs, but a PDF icon
can differ from Xcode's by 1/255 in an edge pixel without a warning, in about 1 of
1,700 bitmaps.** That is open, and to be solved before strict mode is said to
match Xcode for PDFs. Why isn't known: CoreGraphics takes two such edges as one low
in a row and as two higher up in the same row, so what decides isn't in the pair
alone. `data/known_pixels.txt` lists the 5 by hash and size, and the test
`real_pdfs_differ_only_where_known` fails if there is another, or one of them
changes. It needs the PDFs, which aren't in the repository.

That CoreGraphics' drawing is the right reference was checked against Xcode's
own output: 10,576 bitmaps it compiled from those files are, byte for byte, what
`CGContextDrawPDFPage` draws of the source file at that scale. 2,170 of them
aren't what it draws of the copy Xcode stores, and none the other way round, so
the bitmaps are drawn from the source.

PDFs with clips, opacity and strokes, and SVGs whose shapes go over the sides,
had such a check of their own: 1,000 catalogs of two images each. Strict mode
accepts 520 (227 of PDFs, 293 of SVGs), and all are Xcode's, byte for byte. A
set of 600 before it had 2 of 302 wrong, which led to the rules for clips one
after another, for boxes that start beside the canvas and for colours near a
half.

Its plain images had no circles, ellipses or rounded rectangles, so two more
sets were of those, mostly strokes. The first, 1,800 images, had 1 of 444
accepted strokes wrong, a kind refused since. The second, 2,400 images made
once the rules were fixed again, has all 1,205 accepted right: 762 strokes and
443 fills, turned, mirrored and scaled, with capsules, round boxes drawn as
paths and dots of `h.01` among them. Skewed strokes are nearly all refused.

Symbols are drawn by the same rules, but have two gaps of their own, some
rectangles and ties ([Symbol sets](#symbol-sets)).

Of 18 asset catalogs from real apps, 4 of them with vector images or symbols,
all compile strictly: 17 to Xcode's bytes, and one to an order of its own of
the kind `tools/xcode_equivalence.py` accepts.

Everything else is refused, and `--config=relax_actool_vector` accepts this
actool's own drawing of it, by resvg (SVGs) and hayro (PDFs) where it isn't
the scan converter's:

- gradients around a focus off their centre ("Gradients" below);
- dashes, text, images but those of "Images in PDFs", gradients in Display P3, CMYK, and the
  colours "Colours of other profiles in PDFs" below leaves out, in PDFs;
- in PDFs, masks and groups of the kinds "Groups and soft masks" below leaves out,
  and gradients of those "Gradients in PDFs" does;
- in SVGs, what goes through a clip and has an opacity of its own or another clip around
  it, some gradients through one ("Gradients through a clip" below), and a mask;
- in PDFs, what goes through more than one clip that isn't a rectangle, or
  through a rectangle after another whose edge shows in it ("Clips" below);
- strokes at most a pixel wide of the kinds "Thin strokes" below leaves out, wider
  strokes of one line closed onto itself (`m l h`), strokes along curves outside the domain below,
  and in PDFs strokes under a transform that skews or stretches, or adjusted
  (`SA`);
- where all sides of an upright outline are near pixels' edges without being on them:
  clips, what is painted through one, strokes, the shapes of gradients and what a
  group's own canvas holds, and a few fills ("Sides near pixels' edges" below);
- a rectangle with a side in the part of a pixel a canvas ends in;
- strokes of a `rect` with a side that is all corners (5 of 15 turned ones
  differed, and 1 of 16 upright ones), and strokes with a line of 1/10,000
  to 1/1000 of a pixel (a shorter one is left out, as CoreGraphics does).

**Warned of, not refused:** a path of rectangles with a side on the view's lower
edge that also goes below it, or whose points on the edge aren't all at one
height, as a last point beside the first may not be. Of 846 accepted random
images of rectangles written ten ways 2 weren't Xcode's, both of this kind, which
16 of the 846 are; the 92 others with a side on that edge are right, a plain
rectangle drawn to it among them. Of 6,446 drawings made to be of this kind, 236
aren't CoreGraphics', none by more than 1/255. Of 396 more bitmaps of this kind from
Xcode one was far off, in one run only: compiled twice more, it was ours both times.
Strict mode prints one warning for each such file.

How they are drawn:

- **Fills** (`crates/actool/src/cgraster.rs`; its header has the rules):
  CoreGraphics' fixed-point scan converter, found black-box by drawing paths
  through CoreGraphics' public API into bitmaps on a Mac and reading the
  pixels back (the research is on the branch `coregraphics-fills-research`).
  Xcode draws the two kinds of file the same: a PDF and an SVG of one drawing
  give byte-identical bitmaps, but where the image's size ends inside a pixel
  (a PDF's also: "Pages that end inside a pixel" below).
  There an SVG is clipped to its size, its coverage in the last row and column
  scaled by the part left, and a PDF isn't: of 200 random plain fills of each,
  strict mode accepts 149 SVGs and 146 PDFs, and all have Xcode's bytes.
  - A colour's channels times its opacity are found in single precision,
    `c / 255 · (opacity · 255)`, rounded half up: of 684 products that are
    exactly a half, 0.71 of 250 is one that goes down.
  - Rows are cut at the vertices and where edges change places. Which of two
    edges from one vertex comes first follows their order in the path, in
    blocks of 39, 78, 156 and so on, the newest block first. The sizes are the
    edge counts where the order flips in our own shapes: two edges from one
    vertex were put at varied places in a path, with 3 to 300 edges in all, and
    drawn through the public API; the pixel over the vertex tells which came
    first. The answer changes only as one of the two passes the 39th, 117th or
    273rd edge, which are the ends of blocks of 39, 78 and 156 (a million
    drawings, all as this order has it; the sizes past 156 are the doubling
    carried on, not measured). Where three edges or
    more all but meet, such a rule isn't certain: there the shape is drawn with
    the cut and without it, and strict mode warns if a pixel differs. A symbol's
    glyph is refused then. CoreGraphics nearly always does as the rule says, but
    one arrangement of the edges at such a place goes either way, so what
    decides is elsewhere in the shape; not found.
  - The canvas cuts each edge on its own, from its own ends, before they are
    rounded to 1/4096 of a pixel. What lies left or right of it runs along
    its side. A vertex out there cuts no row, unless it is the path's first
    point; where the canvas' top or bottom cuts an edge out there, that point
    stays too. An outline wholly beside the canvas and within its height is
    left out. The first point's part was found by drawing 150 triangles
    through each of 26 clips of ours that go over the side, and looking which
    canvas, given by a plain rectangle, has the same bytes.
  - A curve is halved until its second differences are at most 1/15 of a
    pixel, a limit found to 1e-9 of itself: with one decimal in an SVG's
    numbers, curves exactly on it do occur.
  - `crates/actool/data/fills.txt` holds 26 shapes that need these rules, with
    CoreGraphics' coverage.
- **Colour and compositing:** a grey or RGB colour becomes sRGB bytes as
  `floor(v · 255 + 0.5)`. Each fill composites over the bitmap per
  premultiplied channel as `c · a / 255` plus `d · (255 − a) / 255`, a its
  coverage, each term rounded to the nearest.
- **SVGs in double precision:** CoreSVG keeps an SVG's numbers as doubles, so
  this actool reads the SVG itself (`crates/actool/src/svgfills.rs`) rather
  than from usvg's float32 paths.
  - Circles and ellipses are four cubics. Xcode draws a circle the same
    whichever quadrant its cubics start in and whichever way they turn (a
    probe of all eight). A rounded rectangle starts at the middle of its right
    side and goes down.
  - An arc is converted as the SVG specification's appendix does, its centre's
    numerator and denominator with fused multiply-adds and its angles with
    `acos`, and preceded by a line of no length. 76 of 80 half circles that
    end on a symbol's baseline give the float32 depth Xcode stores; the other
    four are circles whose ellipse is rotated by 45 or 90 degrees.
  - `style` beats attributes, and attributes beat a style sheet's classes. Of
    several classes the last named wins, and of one class's rules the last. A
    style sheet applies only to the elements after it.
  - `display` and `visibility` are ignored: hidden elements are drawn.
    `filter` is ignored on a group and applied to a shape (refused).
- **Placement:** the page or SVG is drawn from the bitmap's lower left
  corner, so where a side's pixels are rounded up, the slack is at the top
  (pages of 200.5 x 150.75 and 200.25 x 150.5 points, PDFs and SVGs, 1x to
  3x).
- **Edges on each other** (`Twins` in `cgraster.rs`), as an outline that turns
  back along itself has, or two subpaths that share a side. Two that start at one
  point with one stepped slope count as a single edge with the sum of their
  windings. If another edge from that point is read between them, that still
  holds when the first such edge has the pair on its right, and mostly doesn't
  when it has it on its left. The pattern was found by comparing 64,000 of our
  own shapes with CoreGraphics' public drawing. It is a level in one pixel.
  Where a pixel hangs on the uncertain part, or on two edges within 2/4096 of a
  pixel of each other, strict mode prints a warning and goes on: of 640 such
  drawings from real SVGs one was a level off.
- **Near-level edges** (`level_edges_in_doubt`): one that rises less than 1/4096
  of its width is drawn upright, at its middle. Of 240,000 random thin polygons
  drawn with CoreGraphics' public API 139 are off, by a level or two in a pixel
  or two, and all 139 have such an edge; the 233,338 without one are all right.
  Which way CoreGraphics takes a pixel there isn't known, so strict mode warns
  where one hangs on it: on 1/4096 of its area where the edge stands or another
  passes its ends, or on another edge's column crossings that drifted below a cut.
  With the warnings above that is 136 of the 139, and 2,173 of the other 6,523
  such polygons. 3 of the 240,000 stay a level off without a warning. A symbol's
  own bitmap isn't checked for this.
- **Shapes the canvas cuts to a rectangle** are drawn by CoreGraphics' rectangle
  path, as a rectangle of its own is: always where they go past the top or
  bottom, and past the left or right unless the outline crosses the top's or
  bottom's height out there (`SD006`), or starts out there partway up the side,
  which leaves a point on it. Of several outlines it is the one the canvas
  leaves anything of. A side that leans by less
  than 1/4096 of its height is upright, past the top and bottom.

The rasteriser was also run over every plain path of the app survey's SVGs at 1x,
2x and 3x, against CoreGraphics' own drawing of each: of 14,232 drawings 347 are
refused and none of the others is wrong. Two were before the rule for cut
rectangles, and a dozen before the one for edges on each other.

#### Sides near pixels' edges

`in_whole_pixels` and `whole_pixels` in `crates/actool/src/cgraster.rs`. Found by filling shapes
of our own through CoreGraphics' public drawing API on a Mac (macOS 27.0.1): rectangles, Ls,
staircases, several boxes and a box with a point along a side, their sides swept across pixels'
edges in 1/4096 of a pixel (a *unit* below), and only the bitmaps read. In units, as points are
rounded to them:

- **An outline is drawn in whole pixels** where each of its sides is upright or level, and each
  is from 31 units before a pixel's edge to 30 past it. That holds for a page's or an SVG's
  fills by themselves.
- **The side that closes it by itself isn't looked at** where it is level, so a box that starts up
  or down may have one level side anywhere: Xcode draws `M0 2.4V12H12.9945V2.4z` in a view of 13
  by 12 so at 1x, and not the same path started along its top. It is looked at where the path
  draws back to its start before it closes, or the canvas' left or right cuts it.
- **A rectangle** drawn so covers what its sides do, but its right and top ends from 63/8192 of a
  pixel before an edge are on it. One with more points along its level sides, or whose corners
  only meet once rounded, is still one; one with a point along an upright side isn't.
  An end that leans by so little that its slope truncates to nothing is upright, where the
  canvas holds all of the outline. Of 800 fills of our own of that kind (4 to 12 points, off
  level or upright by 3e-6 to 0.001 px), compiled by Xcode 27.2 on 2026-12-29, 225 of 1,146
  bitmaps taken without a warning had been a level off without that. An untouched set of 900
  more, with the rule fixed first: 1,209 such bitmaps, none different (252 without the rule).
- **Any other** covers each pixel it touches whole: along a row from 16 units in, up and down
  from one.
- **A side that crosses the canvas' left or right**, even by a hair, is cut there, and what is
  left is no rectangle.
- Whatever is at most 30 units wide or high draws nothing, as before.

A PDF's box of four lines is stored as a rectangle, but drawn from the corner and the way it
was written, which the second rule needs.

**Refused:** one of several outlines a unit high in all (16 of 171 were drawn otherwise), a side a
unit high that another upright one goes on from, and a side that leans by a unit in an outline
otherwise near pixels' edges; and of all but plain fills, whatever this could change.

**Warned of:** a pixel that hangs on where two edges are cut that cross right on a unit ("Open"
below), as one where outlines touch at one place.

**Open:** where two edges cross right on a unit, CoreGraphics nearly always changes their order just
above it, and sometimes at it. Of the 300,000 shapes drawn for this section a pixel shows which in
135, all with an upright edge and one at 45 degrees: 131 were cut above the crossing and 4 at it.
One of the 4 is in set 2 below, a diamond over a box, in units (13834.55, 5860.99),
(18647.64, 10674.08), (23460.73, 5860.99), (18647.64, 1047.90) and x 11075.65 to 16391.98,
y 2318.39 to 7138.15, a level of 255 off in one pixel.

So 33,204 more were made for a pixel to hang on it (drawn through CoreGraphics' public API in the
Linux container):

| Edges that cross | Hang on it | Cut at the crossing |
| --- | --- | --- |
| upright and 45 degrees | 13,409 | 582 |
| upright and slope 2 | 5,302 | 246 |
| upright and slope 1/2 | 4,305 | 209 |
| upright and slope 1/4 | 1,419 | 57 |
| 45 degrees both ways | 4,999 | 196 |
| 45 degrees and slope 2 | 3,770 | 176 |

Every slope goes either way, 4 or 5 in 100 at the crossing. It's more on a row's edge (454 of 1,681
against 831 of 24,143 elsewhere, of those told apart), and there nearly always where the winding rule
leaves a gap that closes at the crossing (369 of 402). Neither that, nor the edges' order in the path,
lengths and directions, nor rounding, nor other cuts nearby tells the rest apart. An app's file can
hold such a shape, corners on quarters of a pixel being enough, so all whose pixels hang on it get the
warning that the image may differ by a level in a pixel (an error with
`--config=strict_actool_vector`). 6 of the survey's image
sets had no warning before and get it, and one of them is a level off in a pixel.

**Untouched checks.** Shapes through CoreGraphics on the Mac, and image sets of SVGs and PDFs
(a third PDFs) compiled by Xcode 27.2 at 1x, 2x and 3x, all made to come near pixels' edges,
drawn before the rules were pushed, opened after it and compared once:

| Set | Compared | Accepted without a warning | of which differ |
| --- | --- | --- | --- |
| 1, shapes | 120,000 | 119,208 | 4 |
| 1, image sets | 900 | 822 (2,466 bitmaps) | 0 |
| 2, shapes | 60,000 | 59,648 | 1 |
| 2, image sets | 900 | 838 (2,514 bitmaps) | 0 |

The four in set 1 were boxes with a side across the canvas' by a hair, the fifth rule, which was
found from them; set 2 was compared after that. Its one is the diamond above, was so before, and is
warned of since. Of the 1,800 image sets this actool took 623 before, with 2
bitmaps wrong. Rarer cases can remain.

#### Clips, opacity and strokes in PDFs

Found by drawing our own pages through CoreGraphics' public API into bitmaps of
the kind whose bytes are Xcode's (32 bits, alpha first, big endian: others
round opaque colours otherwise).

- **A translucent colour** is premultiplied as it is, in single precision:
  `floor(v · (alpha · 255) + 0.5)` per channel (3,000 products near a half, and
  2,300 opaque ones). A grey that near a half can be a level lower, so a page
  with one is refused, but for opaque tenths such as `0.5 g`, which are right.
- **A clip** makes a canvas of the pixels its box touches: of what the page
  leaves of the clip, not of a tip below or beside it. The fill is drawn on that
  canvas, so its edges are cut there, and a shape the canvas cuts to a
  rectangle is one. Each pixel's coverage is the clip's times the fill's, over
  255: rounded to the nearest, or truncated if either is a rectangle.
- **A rectangle through a rectangle** is taken an axis at a time: in each pixel
  the two starts' coverages multiplied, over 255, plus the two ends', less 255.
  The product of the axes, over 255, is truncated too.
- **A lone box is a clip rectangle** however it is written, closed four lines or
  a `re`, with sides at 1/256 of a pixel; only a plain `re` under a mirroring
  transform is an ordinary path (5,000 boxes).
- **A rectangle right after a larger one around it** is multiplied with it
  rather than taken by itself, though the first was restored away with `Q`:
  once something is painted through a rectangle, a later one within it is laid
  over it. That lasts until something is painted without a clip or through a
  rectangle not within the first, and shows where the first ends inside a
  pixel the later one has too (4,000 pairs of rectangles and paths). Through a
  soft mask the very same rectangle counts again too: its edge is then there three
  times over (62 of 255 becomes 3). What was painted first can lie beside the
  page. Such pages are refused; of 5,236 drawn of 6,000 made to come near it, 7 are off.
- **A fill through a clip is a fill of that canvas** in everything: the rules for sides near
  pixels' edges, slivers and rectangles are those of a fill by itself, applied to what the
  clip's canvas leaves of it. An L whose step is up to 30/4096 of a pixel inside the canvas isn't
  drawn at all, and an outline wholly beside the canvas, within its height, is left out. Refused still:
  where the canvas leaves only sides near pixels' edges of a shape that has others beyond it (drawn in
  whole pixels in some bitmaps, by its edges in others) and the two differ; clips of several
  outlines with sides a hair apart at a pixel's edge; and strokes and gradients, for which none of
  this was measured. Untouched: 6,000 clips of our own on two new seeds, 10,715 bitmaps accepted, none
  different (4 more were left out, Xcode not repeating them).
- **A shape whose step is at the clip's edge is refused** where it matters: an L whose
  rest in the clip's pixels is a rectangle but for what runs along their edge is taken for
  a rectangle in some bitmaps (up to 73 levels off here), and a clip that is over a pixel's edge by less than 1/512 of
  a pixel can cut the shape at that edge and not a pixel further out. Each is drawn both ways here, and
  refused where the two differ.
  Together with the strokes "off level by a hair" ("Strokes" below) this was checked on 2026-12-29 with
  10,000 images of our own, made to come near these forms and drawn after the rules were fixed: of
  6,483 bitmaps accepted without a warning 6,482 are Xcode's. The other one is Xcode's too when it is compiled
  again, twice (its first run was off, by 135 levels). Of the 2,841 with a warning 16 differ, by a level
  each; 20,676 are refused. The rules before accepted 45 bitmaps of these that differ, by up to 255 levels. An
  earlier set of 8,000 had 3 bitmaps a level off, whose forms are refused or warned of since.
- **Xcode doesn't always repeat itself.** Compiled three times, 4 in 4,362 bitmaps of ours (whole catalogs
  picked at random) weren't the same each time: one of the three runs had a
  few rows or columns of a stroke or shape in other levels, by 30 to 130, and by up to 240 elsewhere. So a
  bitmap that differs is compiled twice more with its whole catalog before it counts.
- **Open:** a shape through a clip or a mask can be a level off in a single pixel, as
  those 7 are, and right without the clip: about 1 in 1,000 of such random pages. How
  the shape is cut to the clip's canvas must differ in something.
- **A clip over the whole page counts** where the page's size ends inside a
  pixel.
- **A stroke** is outlined in the user's space before a transform mirrors it,
  and `B` fills, then strokes.

#### Groups and soft masks in PDFs

Found as the clips were, with full tables of 256 by 256 levels where two bytes are
multiplied. On 43,800 bitmaps of random pages with nested groups and masks, 19,726
were drawn and sure, and none is wrong.

Four untouched checks followed, each of new random pages compiled by Xcode 27.2
after the rules were pushed, and compared once:

| Pages | Accepted | Xcode's bytes | What the others led to |
|---|---|---|---|
| 1,200 | 211 | 209 | line breaks in a mask's dictionary: a rule |
| 2,000 | 358 | 356 | a mask through a function: refused; a canvas' place in single precision: a rule |
| 2,000 | 332 | 330 | a group through a clip in a mask: a rule; a group and a clip that don't meet but share pixels: refused |
| 3,000 | 513 | 511 | open |

The last two were shapes straight through a soft mask, off in 1 to 8 pixels at 2x
and 3x, and strict mode warned of such shapes for a while. The cause was the mask's
box, below: with it both are right. Of 5,640 bitmaps drawn of shapes and gradients
through masks with boxes and matrices of all kinds, 3 are off, in 1 or 2 pixels.

- **A group** is drawn apart, from nothing, on a canvas cut to the pixels its
  clip's box and its mask's box both touch, so edges are cut there. Each byte
  of it is multiplied by the opacity, then by the coverage it goes through, over 255 and
  rounded each time.
- **Through a mask,** the coverage is multiplied with the mask first: over 255,
  truncated where the shape or the clip is taken for a rectangle, rounded
  otherwise. The colour is multiplied with that.
- **Inside a mask** what is painted rounds up, and what is below shows through
  rounded down. A group through a clip there is truncated where the clip is a
  rectangle and rounded otherwise (360 bitmaps of ours, none off). The mask's value is its
  alpha, or its grey for luminosity.
- **A group through another mask, inside a mask by alpha,** goes through that mask first,
  over 255 and rounded to the nearest, and its opacity comes after, rounded up. Inside a mask
  by luminosity both round up, the opacity first. Found on 2026-12-29 from pages that show
  all 65,536 pairs of a group's alpha and a mask's level at once, at three opacities, with and
  without something below: as Xcode 27.2 draws them, none off. Until then the luminosity
  mask's way was taken for both, and 31,770 of the pairs were a level off without a warning.
  500 random pages with masks in masks: 48 of 948 bitmaps taken without a warning had been
  off. An untouched set of 900 more, with the rule fixed first: 1,695 taken, none off (85
  without the rule).
- **The mask's box** is its form's `BBox` cut to `0 0 width height` of the page *in
  the form's own space*, before the form's matrix moves it, so a mask scaled down can
  end short of the page's edge. It isn't antialiased: it is the pixels it touches.
  Beside it nothing is painted, whatever the backdrop.
- **Not drawn, so refused:** a group or a mask in a colour space other than sRGB's or the
  one it takes over (its colours go there and back); luminosity in RGB; a fill and
  stroke in one through a mask; a turned mask; a mask with a transfer function
  (it is a table over the mask's byte, `round(f(v / 255) * 255)`, and pages whose mask covers
  all of them come out so; but of 3,051 bitmaps of ours 559 differed, nearly all where the
  mask's box is smaller than the page and `f(0)` isn't 0, so what is painted beside the box
  isn't known); in a mask, a group
  through a clip that is also translucent, masked or in a mask by luminosity; a group,
  or a path or an image in one, that doesn't meet what the clip leaves but shares pixels
  with it (CoreGraphics leaves a trace there).

#### Blend modes in PDFs

(`Mixed` in `crates/actool/src/vector.rs`.) Multiply and Overlay, as the PDF reference
defines them; found on 2026-12-29 from what Xcode 27.2 draws of our own pages, each of
which shows all 65,536 pairs of two colours' levels, at some 40 pairs of opacities. With
`S`, `Da` and so on premultiplied bytes, `S` scaled by coverage and opacity first as for
any painting, and `near(v)` the nearest to `v / 255`:

- **Multiply** is `near(S (255 - Da) + D (255 - Sa) + S D)`, all of it rounded once.
- **A whole group multiplied at full opacity**, through a clip or a soft mask or not, is
  rounded twice: `near(S (255 - Da) + D (255 - Sa)) + near(S D)`, its alpha likewise.
- **Overlay** is `near(S (255 - Da) + D (255 - Sa) + X)`, rounded once, also for a group;
  `X` is `2 S D` where `2 D` is at most `Da`, else `Sa Da - 2 (Da - D) (Sa - S)`.
- **Groups are isolated,** whatever `/I` says: what is in one blends with that group's own
  only. `/K` changes nothing either.
- **In SVGs Xcode ignores `mix-blend-mode`:** multiply and overlay come out as normal does.
- Refused, as not checked on an untouched set: other modes; a blended path, image or gradient straight
  through a soft mask; a masked group blended at less than full opacity; blending inside
  a soft mask; a form that isn't a group under a blend mode; images and gradients that
  are blended themselves; and blending with an overprint mode.
- Checked with 900 random drawings, 600 random PDFs without a blend mode and 68 such tables, made after
  the rule was fixed. Stored PDFs: 1,384 taken, all Xcode's. Bitmaps taken without a warning:
  1,674 of the drawings, 2 other; 1,290 of the PDFs, 1 other; 180 of the tables, 13 other. Each of
  those differs at some scales and not at others, in a whole shape or a strip.
- **Xcode doesn't always draw the same.** 3,726 bitmaps of earlier sets were drawn four times:
  48 came out different from run to run, by a whole shape or a thin strip, and of each that
  this actool takes at least one run was its own. The 17 of this check that differ (one of
  them has a warning) were drawn three times more on a Mac, with 1,594 beside them: at least two of the four
  runs of each are this actool's, and none of the 1,611 is steadily another.

#### Colours of other profiles in PDFs

(`crates/actool/src/deep.rs`, `colorsync.rs`.) Fills and strokes in an ICC space of a
matrix, whose three channels have one curve: sRGB's (parametric), a gamma of 2.2 or one
of 1.8, as numbers. Found from Xcode 27.2's bitmaps for some 2,000 pages of ours, with
profiles we wrote; nothing of Apple's was read but those.

- **To sRGB** a colour goes in single precision, by the arithmetic under "The last bits"
  in "Gradients": the curve, the matrix, sRGB's curve back. The matrix is the inverse of
  sRGB's colorants times the profile's, the latter's rows scaled so that white stays
  white. It's clipped, and premultiplied as other colours are. White comes out just
  under 1 in red from Display P3's colorants and in green from Generic RGB's, but not from
  Adobe RGB's, so translucent white is a level down there where the product is at a half
  (25 pages, of five spaces at five alphas). A profile of sRGB's own colorants and curve changes nothing.
- **Black and white** of any other profile whose curves go from 0 to 1, a grey one too, are
  black and opaque white.
- **Where a page is looked at in 16 bits:** where a profile of a wide gamut (as under
  "Wide gamut") is listed as a colour space in the resources of the page, or of a form or
  an image there, painted with or not, or is the output intent's. Lab counts as one. In an
  indexed space, a separation, a pattern's space, a shading, a tiling pattern, a soft
  mask, a group's `/CS` or the page's `/Group` it doesn't count (118 pages with the same
  painting, a profile in one place each).
- Such a page is **drawn into a 16-bit Display P3 bitmap**. A colour is
  `floor(v · (alpha · 65535) + 0.5)` there, sRGB's taken to Display P3 first, its coverage
  the one of 8 bits: `round(s · coverage / 255)`, over `round(d · (65535 - alpha) / 65535)`.
  A group of the page's own space is drawn the same way apart, and each value multiplied
  by the opacity, `floor(opacity · 65535 + 0.5)`, over 65535 and rounded.
- **It has two bitmaps** where a pixel, premultiplied, in sRGB's curve and in 1/4096ths,
  is -102.5 or less or 4109.5 or more in any channel: as for PNGs. Of 240 pages on either
  side -102.54 and 4110.23 did, -102.36 and 4109.40 didn't; pages between are refused.
  Also a page of colours inside sRGB alone can: the pixel where blue ends on white is
  outside it. Each scale is decided alone.
- The one in 8 bits is then what Core Image makes of the other ("The 16-bit rendition"):
  unpremultiplied to 16 bits, to linear light by its table, to sRGB, to a 16-bit
  code, premultiplied and dithered, alpha too. The second is the linear value in sRGB's
  curve, mirrored below 0, times alpha, in half floats, and has gamut 1. Its alpha plane
  (dmp2's mode 2) comes from its own alpha, not the dithered one. Where modes 2 and 3 take
  the same size it's mode 2 (80 images). It has the slice the one in 8 bits has, which
  isn't the whole bitmap at some of a watch's own scales (1,310 renditions, 937 of them of
  watchOS).
- **Otherwise** the page is drawn in 8 bits, as if no profile were listed.
- **Refused:** a colour with a product near a half, but for greys; on a page with two
  bitmaps, colours of other wide profiles than Display P3's, sRGB's where the last bit of
  the matrix could count (within 0.02 of a half of 1/65535), groups of `/DeviceRGB` (a
  pixel in 10,000 or so is off), masked groups, groups through a clip that ends inside a
  pixel (of 107 such pages 13 were a level off in a few pixels, the others right; one
  along whole pixels only crops), gradients, images and thin strokes; in a soft mask, any
  such colour; a group in such a space; CMYK. In a macOS catalog, any image with two
  bitmaps, as for PNGs: Xcode compiles them, in a way not looked at.

Xcode itself isn't repeatable on these: of the same 60 catalogs of 25 pages, compiled
twice, one to four bitmaps differ (in two we looked at, in pixels next to where an outline
crosses itself). The checks count those apart where one run has our pixels.

Untouched checks, of random pages of shapes, strokes, clips, groups and alphas in six
profiles and the device's spaces, drawn after the rules were pushed, compiled twice by
Xcode and compared once:

| Pages | Accepted | Bitmaps as Xcode's | Bitmaps in one run only | Pages with others |
|---|---|---|---|---|
| 1,500 | 1,100 | 3,832 | 0 | 1, and 1 warned of |
| 1,500 | 1,045 | 3,744 | 3 | 5: in 4 a second bitmap for a blend, a rule since |
| 1,500 | 1,145 | 4,169 | 1 | 1 |
| 1,500 | 1,133 | 4,143 | 1 | 0 |
| 1,500 | 1,107 | 4,017 | 3 | 1 warned of |
| 1,500 | 1,108 | 3,977 | 0 | 0 |
| 1,500, 7 in 10 of a size with a fraction, 2 in 5 for a watch's own scales | 1,105 | 6,041 | 1 | 1 |

The last is of the rules as they are now. The two before it lack those for pages that
end inside a pixel, which their pages, of whole points at whole scales, don't meet, and
the two before those one more. The four pages left differ in one or two pixels by a
level, and not by their colours. One is the last set's: a stroke along a line that
crosses itself, whose coverage is a level off in one pixel of the 16-bit bitmap. Two
have a path in a group just beside the clip it goes through, on a pixel of the clip's,
refused since ("Groups and soft masks in PDFs"): 3 more pages of the third and fourth
sets. The other does so in plain `rg` colours as well: the edge of an even-odd path that
crosses itself, still open, so rarer cases can remain.

#### Pages that end inside a pixel

A page of whole points does so at a watch's own scales (`auto-scaling`, 2 × 1.06 and the
like), and one of 20.5 points at 1x. Found from Xcode 27.2's bitmaps for 576 pages of ours,
each drawn with and without a clip, in forms and groups:

- **Painted straight on the page**, nothing is cut at its edge: fills, strokes, gradients
  and images all cover the pixel it ends in as they would any other.
- **A clip to the whole page**, or the box of a form or a group of its size, cuts there as
  any rectangle does, so the coverage counts twice where the path ends there too; a form in
  a form, both of the page's size, cuts twice.
- **What's left of the page around a wider group** isn't such a clip. (In the PDF Xcode
  keeps it is written as one, out to whole points.)

These were drawn another way before, without a warning: a page of whole points with such
a clip or box at a watch's own scales, and there also gradients and images that reach
the page's edge, and gradients over the whole of a page of a size with a fraction at any
scale. `crates/actool/data/pdf_page_edges.txt` has 16 of the pages with Xcode's pixels.

#### Gradients in PDFs

`crates/actool/src/shading.rs`. Axial and radial shadings, as a pattern painted with
(`/Pattern cs /P scn`) and over a clip (`sh`), with exponential functions of exponent
1, stitched ones, sampled ones, and the PostScript calculators that design tools write
(steps of straight lines). Found by passing our own pages through CoreGraphics' public
API, both drawn into bitmaps and drawn into new PDFs.

How they are written:

- **Functions** become tables of 1,365 samples of 8 bits, except calculators and
  sampled ones, which are kept, and come after the catalog in reverse order. The
  objects go: forms, patterns, shadings, states, colour spaces, tables, masks.
- **A sample**, of `i` in `n`: `t = i · (1 / (n − 1))`; between a stitch's bounds
  `u = (t − lo) / (hi − lo)`; the value `fma(u, C1 − C0, C0)`; the level
  `floor((v − min) / (max − min) · 255 + 0.5)`. Fitted to 2,321 values at a tie, then
  none of 9,000 new pages has another table. One number is written otherwise
  (`0.0000175885458` as `0.0000175885`), for a reason not found.
- **Numbers in dictionaries** are read as those in content are ("Numbers read").
- **`sh`** is written as `q`, the clip, `m cm /Sh1 sh Q`. A pattern goes by the page's
  own space, whatever transform it's named under.

How they are drawn, where it differs from "Gradients" below:

- **An `sh`** covers as its clip does: a rectangle is one at 1/256 of a pixel, but one
  that a transform mirrored covers as a path. At an opacity of just 1 it is mixed
  with what is below in one rounding, `(g · a + d · (255 − a) + 127) / 255`, and in a
  mask the same without the 127; 0.9994, whose byte is 255 too, takes two steps.
- **The dither starts** at the top left pixel of what the canvas leaves of the shape;
  through a clip, of what the shape's box and the clip's share; through a mask, of
  what lies in the mask's box; and of a gradient that isn't extended, of the part it
  paints. The shape is cut to the canvas' rows, then its columns, and a point it starts
  from still counts though the second cut takes it away.
- **In a mask** the opacity's product with the colour is rounded up.
- **A shading object painted with again** in a bitmap keeps the table of colours it
  has, where the axis' length is at most the table's size, and else gets a new one by
  "Gradients" below. It does so by `sh` or as a pattern, in forms and groups and at any
  opacity; not where nothing of it is in the canvas, and an equal object has a table of
  its own. Measured with pairs of lengths (2 to 260 pixels and then one of nine), and
  of 9,000 random pages of ours that paint with one shading 2 to 7 times over, none
  accepted differs. A shading that a mask and something else both paint with is refused.
- **Not drawn, so refused:** where the start is within 1/250,000 of a pixel of
  another, would be another with the cuts the other way round (3 of 9,000 pages), or
  hangs on where a curve passes the canvas' top or foot beside it (lines always count
  there, and only some curves, by a rule not found); a piece of a shape without an area,
  or beside the canvas where there's a clip or a mask too; strokes with a gradient; a
  group whose box hangs on a double's last bit; and a pixel too close to call by more than
  a level, as in SVGs.
- **Too close to call by a level:** where the last bits decide between two levels next to each
  other in a gradient's pixel, the image compiles with a warning (`--config=strict_actool_vector`
  refuses it), a symbol's is refused. 800 PDFs of ours with a gradient, compiled by Xcode 27.2 on
  2026-12-29 after this was fixed, and compared once: 611 without a warning, none of their 1,833
  bitmaps different; 162 with one, 4 of 486 bitmaps different, by one level in 1 to 4 pixels.
  In the app survey 32 image sets are warned of so that were refused, 2 of their 153 bitmaps
  differ, by one level in one pixel each. That lets one more catalog compile, 70 of the 229 are
  refused then. The level is one in the gradient itself: how far off a pixel can end up where
  the gradient goes on through a luminosity mask, a mask's function or a group's opacity, or
  another is painted over it, wasn't measured.

Two untouched checks, each of new random pages compiled by Xcode 27.2 (on macOS 27.0.1)
after the rules were fixed, and compared once, byte for byte. The first, 4,000 pages,
had 2,435 the same (77 with a warning), 1,553 refused and 12 that differed without a
warning: 10 for the table a shading keeps, not known then, and 2 with one pixel a level
off. With that rule, a new seed's 4,000 had 2,431 the same (79 with a warning), 1,568
refused and 1 that differed, by a pixel a level off through a clip; and of 900 that paint
with one shading several times 400 were the same, 500 refused and none differed.

#### Images in PDFs

`crates/actool/src/pdfimage.rs`. Images of 8 bits a component in grey, sRGB or
DeviceRGB, with a soft mask of their own size or none, upright or mirrored, through
clips, groups, masks and opacity. Found with images of our own, of noise and of single
pixels, that we passed through CoreGraphics' public API.

**The bitmap to compare with** is one of 32 bits a pixel, little-endian, with the alpha
last and premultiplied: CoreGraphics makes images smaller by other rules in one with the
alpha first and big-endian. Xcode's is the former: read back by AppKit from the
catalogs it made of our pages, 1,344 bitmaps were those CoreGraphics draws so, within the
reader's rounding. Our first rules were measured in the latter, and 611 of 2,400
untouched catalogs differed. Nothing else drawn here hangs on it: 87,895 pages without
images, of all the sets the other rules were measured with and the apps' PDFs, are the
same in both.

How they are written: each with its mask after it, inflated and deflated again; two of
the same contents, mask included, are one; an image's name counts the images, not the
masks.

How they are drawn:

- **Two pixels each way,** down first and then across. A pixel's size in the bitmap is
  `a · scale · (1 / width)`, in single precision; the step from one output pixel to the
  next is the inverse of the matrix of the two sizes, in double precision. The walk goes
  in 32 bits below the point, from the middle of the first output pixel seen.
- **Their weights are eighths,** made with shifts: `near − (near >> k) + (far >> k)`,
  `k` being 4, 3, 2 and 1 for 1 to 4 eighths. A step of exactly 1 or 2 has no 1 or 7
  eighths.
- **A step of 4 and more** takes the nearest pixel instead, each axis by itself; but in
  an image *on whole pixels* only where both axes have such a step, or one has and the
  other's step is 1 or it has a single pixel.
- **The box** goes out to whole pixels, but for 1/256 of one. An output pixel that isn't
  wholly the image's takes the image's outermost pixel; in one on whole pixels, the
  nearest to its middle.
- **On whole pixels** is an image whose four edges, those that are seen, are within
  1/512 of a pixel of the bitmap's (or of its own, where those are the larger), and which
  is painted wholly or not at all: not in or through a soft mask, and through no clip but
  a rectangle that is around all of it or has its four sides within 1/512 of a pixel's
  edges.
- **Refused:** images with `/Interpolate true` made smaller, some JPEGs
  ([below](#jpegs-in-pdfs)) and all other filters,
  other colour spaces, turned ones, RGB ones in a luminosity mask, and one that meets its
  clip within a pixel only.
- **One that is cut:** the rows far from what's seen aren't read, by sixteens (48 and more
  above, or 33 and more below, and fewer where both are cut), a row seen by less than 1/256
  not counted. What is left is drawn as a smaller image whose place is worked out anew, from
  its own top and foot: that is where the row or the column that 1 in 100 had drawn by
  another last bit came from (4,152 bitmaps of our own, each beside Xcode 27.2's pixels).
  Refused are those where a place's last bits change a pixel, and mirrored ones; one whose
  clip ends right on a row of the image's own where that decides whether it is cut; one upside
  down with a row halfway between two eighths, which went the other way in one of ours; and
  one as below that starts within a pixel.
- **A JPEG is cut sooner, and otherwise.** 900 PDFs of our own (seed 1 of a generator that
  hides 1 to 52 of an image's rows at the top, the bottom or both), each compiled by Xcode
  27.2 at 1x, 2x and 3x. Up to 15 rows hidden at an end all of them are there; from 17 on just
  the seen ones are, to the row and not in sixteens, a row seen by less than 1/256 not counted;
  and each end goes by itself. 16 rows came out either way, so 16 to 17 are refused, and so is
  one with a pixel that hangs on the last bits of the walk. None of the 1,551 bitmaps with JPEGs
  accepted then differed, and 23 of the 789 refused ones did. An untouched set of 900 more,
  drawn after the rule was committed: 1,620 accepted, none different, 759 refused, 33 of them
  different.
  One decoded at a smaller size with any row hidden wasn't measured and is refused.

Of 25,788 whole images of all sizes none had a pixel wrong; of 7,060 pages with
masks, clips, groups and opacity none accepted had.

Those didn't cover a whole image that reaches past the bitmap, or past what clips it, at
the top or the foot. Of 348 such bitmaps of ours, compiled by Xcode 27.2 and compared with
its pixels, 3 were other than drawn by these rules, without a warning:

- Two started 0.0866 and 0.1 of a pixel above the bitmap and went down at exactly one pixel
  a step. All their rows were other: they were blended from two of the image's, not taken
  whole.
- One had its first row other. Its top is its foot plus its rows times a row's height, and
  Xcode's pixels fit that being rounded once, not after each of the two. With that all 346
  others are the same.

An untouched set of 1,500 images past the page's top or foot (4,500 bitmaps, 168
refused) then showed 8 of 4,332 wrong, all at one pixel a step and starting within a pixel: 0.1 to 0.17
of one off, with two rows or more hidden, Xcode took whole rows, and from 0.2 off, or with no
whole row hidden, it blended two. That's 18 images, too few to say where the one ends and the
other begins, so an image is refused wherever the two come to other pixels. So is one of
two pixels a step that starts within a pixel, down or across: of an untouched set of 3,000 images
past the page or a clip, most of them cut, 1 of the 7,554 bitmaps accepted was wrong, of that kind,
and Xcode took whole rows and columns in it. With those refused too, a new untouched set was drawn
after the rules were fixed: 2,200 PDFs with an image that is cut and 800 of smaller ones, whole and
cut (seeds 29211100 and 29211101), compiled by Xcode 27.2 and compared once. All 7,458 bitmaps
accepted have Xcode's pixels at 1x, 2x and 3x; the other 1,542 are refused, 19 of which would have
differed. In 5 of the 3,000 it is the refusal that is wrong: they were right without it. 1,827 of
the accepted were compiled twice more, picked by the seed, and all came out the same. Rarer cases can remain.

Two untouched checks of 2,400 new random pages each, compiled by Xcode 27.2 (on macOS
27.0.1) after the rules were fixed, and compared once, byte for byte. The first had 1,627
the same, 162 refused and 611 that differed without a warning, for the byte order above.
The second, with the rules measured again and a new seed, had 2,048 the same (2 with a
warning), 352 refused and none that differed.

#### JPEGs in PDFs

`crates/actool/src/photo.rs`. A JPEG decodes to different levels in different decoders,
by one or two and more around edges. A baseline JPEG of at most a million pixels, grey or in
colour, is decoded here as CoreGraphics decodes it, drawn by the rules for images above, and
stored as Xcode stores it.

**How it was measured.** We wrote JPEGs of our own from coefficients we chose, a PDF page
around each, and had the public `CGContextDrawPDFPage` draw them into a bitmap of the
kind above, in the container with Xcode 27.2. Only our files went in and only
pixels came out. Pages with one coefficient a block gave the transform's factors, single
edges at different heights and tables gave when a block is smoothed and to what, and
squares of one colour gave the colours. 1,500 more pages drawn smaller gave the reduced
sizes, and catalogs of such pages compiled by Xcode's actool what is stored.

- **The transform** is the usual fast one (Arai, Agui and Nakajima's) in whole numbers:
  a coefficient times its table's entry is multiplied by a factor with 12 bits below the
  point, products inside are rounded at 15 bits, rows go before columns, and
  `((v + 16) >> 5) + 128` is cut to 0…255. Its steps wrap at 16 bits, which only
  coefficients far from a picture's reach: refused from 32,000 on.
- **Blocks with an edge are smoothed** in a picture of at most 640 pixels a side, in the grey or the brightness and never in a
  colour difference. Such a block has all of these: a table whose first entry is 4 or
  more; a coefficient other than 0 on the seventh diagonal or past it; 32 levels or more
  between its lowest and highest; more than 32 pixels whose neighbours up, down, left and
  right in the block are all on their own side of the middle of those two; and at most 12
  changes of side from a pixel to the one below.
- **To what:** each of those pixels becomes the rounded mean of itself and those
  neighbours. The block is transformed forward again, and each coefficient but the first
  is kept within half its table's entry of the file's; the first stays the file's. Then
  it is transformed back.
- **Colour differences of half the size** are enlarged within their block of 8 by 8:
  nine parts of the pixel, three each of the nearer one beside and above or below, and one
  of that between them, `(sum + 7 + x % 2) >> 4`. The block's outermost pixels stand in
  for those beyond it.
- **Colours,** with `r` and `b` the differences less 128: `R = Y + ((179 r + 64) >> 7)`,
  `G = Y + ((−44 b − 91 r + 64) >> 7)`, `B = Y + ((227 b + 64) >> 7)`, cut to 0…255.

- **Made smaller,** a picture is decoded at an eighth, a quarter or a half of its size where
  at least 8, 4 or 2 of its pixels go to each one drawn, both across and down. The size is
  rounded down, and the pixels that this leaves are then drawn as any image's. Nothing is smoothed.
  - A block comes from its first coefficients, 1, 2 by 2 or 4 by 4, each times its table's
    entry, as `((v + 4) >> 3) + 128` cut to 0…255. The first alone is `v`; four are added
    and taken away; sixteen go through the usual 4-point transform, down and then across,
    with 17734, 25080 and 60547 at 15 bits, each product rounded.
  - A colour difference of half the size is made only half as small, so none is enlarged.
- **Other segments change none of its pixels:** Exif's (whatever orientation it says), a colour profile,
  Photoshop's, a comment, Adobe's where it says the usual colours, no JFIF one, and
  components numbered from 0.
- **Restart markers** (a segment that says after how many units, then one after each so many)
  change nothing but where the bits and the counts of the means start again. 300 PDFs of ours
  with a marker after every 1 to 2,606 units, compiled by Xcode 27.2: of the 220 accepted all
  660 bitmaps and 220 stored PDFs are Xcode's. A marker that's missing or of another number is
  refused.
- **Stored,** a JPEG without a mask is kept byte for byte (`/DCTDecode`), and a grey one also
  with a mask. One in colour with a mask is stored decoded: each colour goes through
  `p = round(c × a / 255)` and back, `min(round(255 p / a), 255)`, 0 where `a` is, and is
  drawn like that too. A mask of 255 everywhere is left out, but a grey JPEG keeps it.
- **One with a colour profile of its own is refused** where it's kept as it is. Its profile
  changes no pixel, however far it is from sRGB, but in the stored PDF Xcode gives the image
  that profile as its colour space, and not sRGB, where it is whole, in one segment and for
  as many colours as the JPEG has. 200 JPEGs of ours with such a segment in PDFs, compiled by Xcode 27.2: none
  of the 453 bitmaps accepted before differed, and the stored PDF did for all 46 in colour
  without a mask whose profile was one in one segment for red, green and blue, for none of the
  58 in colour with a mask, and for a grey one with a grey profile. With a profile cut
  short, in two segments, or for other colours the stored PDFs were the same; those are refused too.

**Untouched checks,** each from a new seed after the rules were fixed and compared
once.

- Coefficients at the picture's own size, grey: the first, of 38,400 blocks, had 6 different, all
  on a page of coefficients so large that the steps wrap; those have been refused since, and the
  second, of 38,400 new blocks (6,928 of them smoothed), had 96 refused and none different.
- Colour at its own size: 400 pictures of 1 to 170 pixels a side, 100 with colour differences of
  full size and 300 of half, had none refused and no sample different in 2,808,088 pixels.
- Whole image sets compiled by Xcode's actool, at 1x, 2x and 3x: 600 pages with a JPEG of 8 to 699
  pixels a side, smaller and larger than drawn, mirrored, clipped, faint, with shapes before and
  after, masks and the segments above. 428 were accepted: none of their 1,284 bitmaps and none of
  their 428 stored PDFs differed. The other 172 were refused, 10 for a comment in the JPEG;
  those are read since, and none of their 30 bitmaps and 10 PDFs differed.
- The ICC's `sRGB2014.icc`: 200 new pages that carry it, compiled by Xcode's actool on a Mac.
  148 were accepted, 124 of them with a colour JPEG and 24 with a grey one: none of their 444 bitmaps and
  none of their 148 stored PDFs differed.

Of the app survey's 107 image sets with a JPEG in a PDF, 32 now compile, and all their 33 stored PDFs
and 99 bitmaps are Xcode's. No catalog compiles as a whole for it: each one holds something
else that is refused. Rarer cases can remain.

**Refused, since not measured or not known:**

- one with a mask that is made to a half or less: its colours are then drawn in another way;
- one of more than a million pixels, which is decoded in another way, or of more than 4,096 a side;
- one in a group or a soft mask, with `/Interpolate true`, or in a colour space other than
  `/DeviceGray`, `/DeviceRGB` and an sRGB profile;
- one compressed again by another filter, or of another size than its image's;
- any other segment, colours that Adobe's says are something else, components numbered in another way,
  something after the file's end;
- progressive ones, and colour differences of other sizes.

#### Document types in SVGs

An SVG or a symbol may start with a `<!DOCTYPE …>`, as Adobe Illustrator's do. It
changes nothing by itself, whatever it names. Its entities are put in where they're
used (a namespace, a colour, a path's `d`, a whole element), and an attribute's
default value isn't: a path without a `fill` stays black where an `<!ATTLIST>`
gives it another. 35 catalogs of our own through Xcode's actool in the container on
2026-12-27: ten kinds of document type, each for an image, a preserved one and a
symbol, and entities in five places; ours were the same bytes. The case
`svg-doctype` holds four of them; a Mac with Xcode 27.2 (27B52) gives the same bytes.

#### Clip paths in SVGs

`crates/actool/src/svgfills.rs`, `through`. Found with SVGs of our own that we drew with
AppKit's public `NSImage`, and with the same shapes in PDFs of ours drawn by CoreGraphics:

- A shape goes through a clip as it does in a PDF, by the rules of "Clips".
- The clip is placed in the space around the element that names it: neither that
  element's `transform` nor the `clipPath`'s moves it. A shape in the clip keeps its own.
- Several shapes in a clip are one outline. It is filled by the nonzero rule always:
  `clip-rule`, of any value and anywhere, changes nothing (277 SVGs of ours, `SD009`), nor
  does `fill-rule` in a `clipPath` (18 probes, and 420 with stars).
- A clip that is `none`, isn't there or holds nothing clips nothing. One with a rectangle
  around the whole canvas is drawn as if it weren't there.
- **A lone upright box** is a clip of another kind for CoreGraphics. Where a view box that
  scales, or a transform around the clip, places it, a last bit can decide whether it is one
  (55 of 971 went against our numbers), so an image that comes out otherwise by the two is
  refused. Where neither does, none of 1,259 was wrong.

Of 24,000 new random SVGs, drawn once those rules were fixed, 21,970 are accepted and 3 of
them have one pixel a level off, the known kind above.

An untouched check: 3,000 new random SVGs, with colours, overlaps, several shapes and
other canvas sizes, compiled by Xcode 27.2 once the rules were fixed, and compared once,
byte for byte. Strict mode accepts 2,516 (178 with a warning) and refuses 484; none of
those accepted differs.

#### Gradients through a clip

`crates/actool/src/clips.rs`. Found from the bitmaps that Xcode 27.2's actool makes of SVGs of
our own, with shapes, clips and gradients placed at random or one apart from the other. Below,
a *box* is a closed `path` that is an upright rectangle, as a clip or as a gradient's shape; a
gradient in one is itself painted through that rectangle ("Coverage" under "Gradients" below).

- **A gradient in a box, through a box:** what the two share is one rectangle, rounded to
  1/256 of a pixel after that.
- **A gradient in another shape, through a clip:** the shape's coverage is multiplied by the
  clip's, as a fill's is.
- **A gradient in a box, through a path:** the path is covered as if the bitmap were only the
  pixels the box touches, which moves its last bits, and the dither starts there too.
  Something painted before through the same element's clip leaves the path covered in more
  pixels, and that holds.
- **A rectangle painted through counts again** for what is painted after it through one inside
  it. Whatever ends inside a pixel is then thinner there than its own clip makes it. That goes
  on, one in another, until something is painted through a rectangle that isn't inside the
  last, which drops that one, or without a clip, or through a path, which drops all. The same
  rectangle again doesn't count, but a gradient in another shape counts its own clip once more
  if something was painted through it before.
- **Several rectangles** are multiplied along each axis: the product of their starts and that
  of their ends, less 255, each product over 255 and truncated; then the two axes' product.
  For a fill that comes before the shape's coverage, for a gradient after it.
- **A gradient on a shape with nothing in it** (an empty `d` or none, a `rect` without a width
  or a height, a `circle` without a radius) fills the whole clip in Xcode's bitmaps, and
  without a clip the whole canvas, when it is in `userSpaceOnUse`. One in the shape's own box,
  or a plain colour, draws nothing there, and neither does any of them on a path of one
  point or one line. Measured with 195 SVGs of our own on a Mac with Xcode 27.2. All
  gradients on such shapes are refused, those of strokes too, which weren't measured. Before,
  40 of the 195 were compiled without a warning and differed; now 78 are, and none differs.

In PDFs, a page where a rectangle would count again was refused before and still is.

**Not known, so refused:** a second gradient through one path; a gradient in another shape
through a clip inside a larger one; one inside a rectangle that ends inside a pixel, when
there were two before or the clip is a `rect`; a box through a path, inside such a rectangle,
or after something that was painted beside the path; a shape and a clip that both end in one
pixel, inside another rectangle.

**Untouched checks.** Four sets of new random SVGs, each from a seed chosen after the rules
were pushed, compiled by Xcode 27.2 at 1x, 2x and 3x and compared once. After each difference
the kind was refused or its rule corrected, and a new set drawn:

| Set | SVGs | Bitmaps accepted without a warning | of which differ |
| --- | --- | --- | --- |
| 1 | 1,600 | 3,639 | 14 |
| 2 | 2,400 | 4,758 | 7 |
| 3 | 2,400 | 4,707 | 11 |
| 4 | 2,400 | 4,611 | 1 |

In set 4, 1 of 4,611 differed; two repeat runs of Xcode matched ours. Of its 2,400 SVGs, 1,537
were accepted, 20 more with a warning, and 843 refused. The final rules, used on the earlier
sets again, leave none of their accepted bitmaps different. Rarer cases can remain.

#### Opacity

Sixteen of our own SVGs, all exact, and seven more with gradients in them:

- **`fill-opacity`, `stroke-opacity`, `opacity` on a shape with one paint, and
  `rgba()`'s alpha** multiply into one number, and the premultiplied colour's
  bytes are each channel times it, rounded.
- **`opacity` on a group, or on a shape with a fill and a stroke,** draws it
  apart, and scales each byte of that by the opacity as a byte. A group within
  such a group takes the outer one's opacity as well as its own, and then the
  outer one's again. So does a shape with an `opacity` of its own other than 1;
  one with `fill-opacity` alone doesn't (196 random nests; `SD007`).
- **Not as CSS has it:** `#rgba` and `#rrggbbaa` paint nothing, and a
  percentage for an opacity is ignored (refused here, as `hsl()` and colours
  without commas are, which are drawn otherwise too).

#### Gradients

`crates/actool/src/gradient.rs`. Found by drawing our own gradients through
CoreGraphics' public API, then from some 230 of our own SVGs compiled by
Xcode's actool.

- **Colours:** CoreSVG names no colour space, so stops are converted from sRGB
  to Generic RGB (clipped to it), interpolated there unmultiplied, and
  converted back, all to the last bit ("The last bits" below).
- **A table of colours:** the axis' length in pixels and two more, rounded up
  to a multiple of 16, at most 4,096, decided in double precision to its last
  bits: a length that near to the next size is refused. The first and last entries are the
  colours at 0 and 1; the `N` between hold the colours at `(i + ½) · (1 / N)`,
  in single precision. Of stops at one place the last is the colour there.
  A pixel whose centre is at `t` takes entry
  `(t + 1/N) · ((S − 1/256) / (1 + 2/N))`, rounded down, `S` the table's size,
  each operation in single precision.
- **`t`** of a linear gradient is linear in the pixel, counted from the top
  left of the shape's box. The axis' start from there, the way to its end and
  that way turned by a right angle in the gradient's own space are rounded to
  single precision; the three factors found from them in double precision are
  too; and `t` is stepped along each row in single precision from
  `(x·½ + y·row) + constant`. A radial one's is the pixel's way from the
  centre in the space where its circle is the unit circle: that space's matrix
  to the pixels, from the same corner, is rounded to single precision, inverted
  in double, and rounded again; `x` and `y` are stepped along the row as a
  linear `t` is, and `t` is the root of `x·x + (y·y)`, the first product fused
  with the sum. Its axis is the radius and the way from the focus to the centre,
  measured along the gradient's own x; with the focus off the centre, only the
  circle through the pixel is known, not its last bits (refused).
- **Dither:** each premultiplied channel becomes a byte by an ordered pattern
  of 16 by 16 thresholds, 256 different ones, from the top left pixel of the
  shape's box: that of what the canvas' top and bottom leave of the shape, its
  sides rounded to 1/4096 of a pixel. A row takes the pattern's columns one by
  one; in fours (0, 1, 1, 2, then 1, 2, 2, 3) where the whole row is one
  colour, a linear gradient's down the page or beyond the circle; and in pairs
  (0, 1, 1, 2, 2) for circles around one centre whose y doesn't change along a
  row, unless the row, as a line, is beyond the circle.
- **Coverage:** the gradient is drawn through its shape as a clip, by the
  shape's own fill rule even for a stroke's outline. A closed `path` of four
  corners, exactly upright, is a clip rectangle: its sides are rounded to 1/256
  of a pixel, each axis covers 255/256 of what's inside, truncated, and both
  their product over 255, truncated. That holds for a `path` begun rightwards
  and then down (70 of 70), and for a `rect` only when mirrored left to right (8
  of 8); a rectangle begun another way is refused (2 of 4 begun downwards
  weren't clip rectangles). Every other path covers what its fill does.
- **Painting:** the shape's opacity scales the pixel's bytes, then its
  coverage does.
- **The SVG's side:** the box of `objectBoundingBox` is that of the control
  points in pixels, its corners taken back to the user space and boxed again,
  so it grows around a turned or skewed shape. For the fill of a `circle`, an
  `ellipse` or a `rect` the points are the corners of its own box; for a stroke
  they are the outline's. Stops are sorted by offset (SVG clamps them),
  `spreadMethod` is ignored, a percentage in the user space is its share of
  one, and an axis of no length runs one unit along x. A focus off the circle's
  centre is refused: its table's size isn't known.

The arithmetic of a linear gradient's `t` was found by moving the axis of a
gradient of alternating black and white entries, through the public API, until
one pixel took its next entry: each of 8,000 such places tells the rounding of
one step. The images then agreed: 7,400 gradients of ours, scaled, turned,
skewed and clipped, without one pixel off.

**The last bits.** (`crates/actool/src/colorsync.rs`.) The golden cases
`exact-gradients-colour` and `-radial` depend on the colour management of the
macOS Xcode runs on; a Mac and the container, both with 27.0.1, agree. Run
`tests/actool_vector/update_expected.py` for them again with each new Xcode or
macOS version. How the colours are
rounded was found in December 2026 from inputs and outputs alone: float images
of colours we chose, drawn into float bitmaps of another colour space with
`CGContextDrawImage`, and gradients of ours drawn into float bitmaps, on macOS
27.0.1. No binary was read; each number below is the one that reproduces the
outputs.

- *Powers.* A power is `exp2(g · log2(x))` in single precision. Drawing greys
  between calibrated RGB spaces of our own gammas (`CGColorSpaceCreateCalibratedRGB`)
  gives the powers of `x` for chosen `g`; sweeps of `g` show where each output
  steps, and so `log2(x)` to well below a last bit. With `x = 2^e · m`, `m` from
  √½ to √2 and `t = m - 1`, it is a polynomial of degree 6 in `t` times `t`,
  plus `e`, with other coefficients for `t < 0` than above it; its even and
  odd terms are summed apart, fused, in `t²`. `exp2` is one of degree 5 in the
  exponent's fraction, by Horner's rule, fused, times the fraction, plus 1. The
  coefficients were fitted by linear programmes to where the outputs step and
  their last bits then searched. (An arrangement of the terms can only be ruled
  out with coefficients fitted to it.) Of 39,895 logarithms and the 389,594
  powers hardest to tell apart, none is off.
- *Curves.* sRGB's is `(x · 1/1.055 + 0.055/1.055)^2.4`, fused, and back
  `(k·y)^(1/2.4) - 0.055` with `k` one last bit above 1.055^2.4; Generic RGB's a
  gamma of 1.8, never below `x / 16`, and back never above `16 · y`. Greys: none of
  1,048,576 off, each way.
- *Matrices.* Green's product first, then red's and blue's, fused. The
  coefficients start from the two profiles' public colorants; the last bits are
  those that reproduce the outputs: none of 300,000 random colours is off, each
  way.
- *Interpolation.* In double precision, `a · (1 - w) + (b · w)`, the first product
  fused with the sum, from offsets in double precision; its result is rounded
  to single and converted. An entry is that times `(opacity · 255)`. Of 6,000
  random gradients of two to five stops, no entry's float and none of
  22,272,000 dithered bytes is off.
- *A radial `t`.* From gradients whose entries are all different colours, which
  tell the entry each pixel took: none of 86 million pixels is off, of 280
  circles of ours scaled, turned, skewed and clipped to a path.

The same from Xcode's side: the outputs of its actool (27.2) for 1,600 random
SVGs of ours with a gradient each, linear and radial, plain, turned, stroked,
translucent and in groups, compiled on macOS 27.0.1, told two more things (stops
at one place, and the colour before two at 0); with those, every one accepted
is Xcode's file byte for byte. The 55 catalogs of the first
survey, compiled by Xcode on a Mac, are too, all accepted now, and that Xcode's
files for them on the two systems are the same.

An untouched check: 1,500 more random SVGs, their seed taken from the hash of
the commit that held the rules (928060194), compiled by Xcode's actool on macOS
27.0.1 and compared once. 1,498 are Xcode's files byte for byte, 2 are refused,
none differs. (Before, 51 of 250 gradients between colours were accepted.)

A table's size is refused where the length is within the last bits of a larger
one and the axis is diagonal (of 50 such of ours 9 had the other). A row is
beyond the circle where its single-precision `y` is over 1 (350 circles of ours
that a row only touches, or crosses between two pixels). The rules above for boxes, clips and the dither's
start came from 1,500 random fades (600, then 900); those they were checked
against are under "Vector images' bitmaps".

#### Strokes

A stroke wider than a pixel is the nonzero fill of its outline, which this
actool builds as CoreGraphics' public `CGPath.copy(strokingWithWidth:)`
returns it (`crates/actool/src/cgstroke.rs`): offsets of the lines and cubics
on each side, joins, caps and closed contours. Filling that outline gives
CoreGraphics' own stroke in every case accepted.

- **A subpath of no length** (`m x,y h` too) draws its cap: a circle for a
  round one, starting at (−√½, +√½) of the half width; for a square one, a
  square turned 45 degrees, starting at its left corner; for a butt one,
  nothing.
- **Off level by a hair is refused or warned of.** A stroke wider than a pixel along a line
  that is level or upright but for 2/256 of a pixel at most comes out otherwise in Xcode's bitmaps
  now and then. Where an edge of it is as near a pixel's, a whole row or column of pixels can be
  filled that the edge only just touches, or not: refused. Elsewhere a level or two differ along it: a
  warning. `0 G 3 w 0 6.5000953 m 33 6.5000958 l S` is one of the first kind, a row
  more at 2x and 3x. Of 2,400 of ours that are level or upright to the last bit, none of
  the 1,938 bitmaps accepted differed; one with an edge that near a pixel's gets the warning all the same,
  and so does a leg no longer than 8/256 of a pixel. Which of them Xcode draws which way isn't known.
  Untouched: of 4,000 level strokes with round ends on a new seed 1,542 bitmaps were accepted without
  the warning, none different, and of 8,818 with it 26 were, each by one level (5 more were left out).
- **Curves** are cut into pieces in four steps, found from the outlines the
  public call returns for our own random curves (`d` is half the width):
  1. If the control polygon's two turns aren't the same way, the curve is cut
     where x″ and where y″ changes sign. The signs are those of the rounded
     differences ((p2 − p1) − (p1 − p0)), so three points evenly spaced along
     an axis are cut at whatever parameter the rounding gives. Such a cut at
     the curve's own end is left out; with one at its start, none of these cuts
     is made. Both sides are cut as the curve is drawn (1,500 curves with a cut
     at an end, each side). A cut whose point is less than 0.0003 px from the
     cut before it isn't made: of 11,397 such pairs the farthest that left out
     the piece between them were 0.00029952 apart, the nearest that didn't
     0.00030010. Of two parameters less than 1e-6 apart x's counts as the first.
     Which way a corner turns is the sign of a.x · b.y − a.y · b.x rounded once,
     with a.y · b.x rounded before: of the 160,000 curves below 31 whose first or
     last three points are in line but for rounding come out otherwise with both
     products rounded, and none does with this. An untouched set then had 40,000
     curves with three points nearly in line, at 1x, 2x and 3x (seed 29211103): of
     26,362 accepted all have CoreGraphics' outline, 529 of them curves where the two
     ways of rounding give different signs. So have Xcode's pixels all 4,266 bitmaps
     accepted of 3,000 PDFs of such strokes (seed 29211102), 27 of them with a
     warning; 822 were compiled twice more, and all came out the same. Strict mode refuses a curve in a single line that goes back over itself
     (15 weren't cut as here).
  2. A piece whose control polygon turns more than a right angle at either
     corner is halved, until none does.
  3. Each of those is fitted: ends on the exact offsets, and handles along the
     curve's own with lengths linear in `d`. A handle whose cross product with
     the curve's tangent at ½ is 1e-4 px² or less gets the point X = (8M −
     P0 − P3)/6 instead, M being the offset middle.
  4. A fitted piece is halved, four times at most, unless the true offset at
     0.1, 0.3, 0.5, 0.7 and 0.9 is within 0.1 px of it. The search for the
     nearest point starts at the same parameter, and takes an end of the piece
     instead if that is nearer.

  Strict mode accepts a curve when none of these decisions is near its limit,
  the distance the search goes down has one minimum inside the piece, and no
  bend is tighter than 0.04 px (CoreGraphics puts runs of short lines around
  those). A quadratic's outline is that of the cubic it equals (6,000 of
  6,000).
- **A curve with a missing handle** (a control point on its end) has no corner
  there, and bends without limit towards that end; neither changes how it is
  divided. A piece cut from it keeps the handle missing to the last bit, which
  the outlines picked: with it a rounding off, 5,345 of 20,000 such curves came
  out divided another way or with other handles. Where one also turns by 9
  degrees or more in the part tighter than 0.1 px it is refused (the four found
  to differ so turned 57 degrees or more).
- **How the limits were found** (2026-12-27, in macOS 27 in a container, by
  the public `CGPathCreateCopyByStrokingPath` alone): 180,000 random curves of
  ours, 80,000 of them with a missing handle, with every cap and join, against
  these rules. Of 26,849 whose only doubt was a bend of 0.025 to 0.2 px none
  differed. Where the distance had one minimum in every piece none of
  41,691 differed; where it had more, 10 of 6,711 did, and no way of searching
  that was tried gives them all. A cusp in the offset of an S-shaped curve,
  refused before, was behind none of the differences.
- **Curves that turn both ways** were refused where one of the two turns was
  all but nothing or two cuts were near each other. On 2026-12-29 the same call,
  in the same container, outlined 160,000 curves of ours, most of them of those
  kinds. From the first 80,000 come the two rules on near cuts above; a small turn
  changes nothing down to 1e-9 px². They also narrowed three of the
  margins around step 4's limits, none of whose 3,400 curves differed. The
  other 80,000 were compared once, after the rules were fixed: of 62,897 accepted
  none differs (by more than 1e-7 px); the 17,103 refused have 822 that do.
  Before, 29,799 were accepted. Refused still: near the
  two limits, and a cut within 0.0003 px of the curve's own end.
  Compiled by Xcode, 10,000 images of ours of such strokes, one to three each, drawn after
  the rules were fixed: 14,309 of the 14,313 bitmaps accepted without a warning are Xcode's, and
  the other 4 too when compiled again, twice. Of 4,566 with a warning 5 are a level off, and 3 more were
  only in Xcode's first run. A set of 3,000 before it had one bitmap a level off in one pixel: a
  square cap that the canvas cuts to a rectangle, whose curve goes under the canvas beside it.
  Such strokes are refused since where drawing them as a rectangle comes to something else.
  Of 1,000 more images later that day one bitmap was a level off in two pixels, without a
  warning: a curve whose first three points are in line, at 3x, where the two ways of rounding
  differ (step 1). The curves outlined before were accepted only where no turn was that near
  nothing, which a PDF's strokes needn't be, so that check hadn't seen it.
- **A line shorter than 1e-4 px** is left out, and what comes next starts where
  it did, not where it ended: all 3,147 first, last, middle and closing lines
  of 3e-5 to 1e-4 beside others that aren't in doubt, and in 4,000 shapes with a
  line of 1e-9 to 0.1 the limit lies at 1e-4 too. Refused: a subpath of
  nothing but such a line, and lines up to 1/1000 px (36 of 3,116 were joined
  another way).
- **Coordinates:** a pixel's y is height · scale − y · scale, in that order,
  to the last bit, which the images picked: it decides where evenly spaced
  points are cut. How a transform rounds isn't known, so under one strict mode
  refuses curves whose cuts hang on it. A stroke that its transform mirrors is
  outlined before that and mirrored with its outline, which the images picked
  too: outlined afterwards, 3 of 48 mirrored strokes had a pixel a level off.

- **A level line** has long sides that are in several pieces with a flat or a square end or as
  a curve. Where those are off level by less than the units show, the outline is a rectangle
  once rounded and is drawn as one, as a fill is. Until 2026-12-29 it was drawn edge by edge
  here, and the pixels of its ends, or a whole row, could be a level off without a warning: 58 of
  576 bitmaps of 600 such strokes of ours. With this all 1,800 of them are Xcode's. An untouched
  set of 900 more: 834 bitmaps taken without a warning, none different (86 without the rule).
  An upright line never differed. Outlines that go past the canvas came out either way in 600
  strokes along its edges, so those are drawn as before, and refused where the two ways differ.

Compared with Xcode's output, all 1,867 random stroked SVGs that strict mode
accepts (arcs, quadratics and cubics, with every cap and join, some of them
transformed) have its bytes.

#### Thin strokes

A stroke at most a pixel wide isn't the fill of an outline: CoreGraphics draws
each line of it on its own, a pixel wide, and multiplies the levels by the width.
What follows was measured on 2026-12-27 in macOS 27 in a container: own lines and
paths drawn by `CGContextStrokePath` and the other public calls into bitmaps of 40
by 40 pixels, whose levels were compared with a model of ours in whole numbers.
Only what went in and the pixels that came out were used.

- **Rounding:** every number is rounded by adding a half and cutting towards
  zero (-5.3 is -4). Places are in 1/4096 of a pixel, taken from single precision.
  The step from row to row is the line's slope times 4096, the slope the
  difference across times the single-precision inverse of the one along.
  (700 lines from pixel corners, then 2,100 from anywhere.)
- **A line** goes along its longer axis, in rows of pixels where it's steep, and
  where it's flat in columns likewise, from its lower end. Half its width across a
  row is 2048 · √(1 + slope²). Each side's places at the row's foot and top are cut
  to 1/256 of a pixel; the pixel a side starts in is covered by the triangle it cuts
  off, or by the mean of its two ends where it stays in it. The pixels between
  have what is left of the width. Where the first row's line touches four pixels
  the third has the second's level, times the row's part again.
- **The ends:** the first and the last row's levels are times the part of the
  row the line covers, each product cut. Caps aren't drawn, nor are joins.
- **The width** is taken in 1/65536 of a pixel, cut, and each level times that is cut.
- **A lone line along the pixels** is a filled rectangle, longer by half the
  width at each end for round and square caps. Its start is cut to 1/256 of a
  pixel, its end goes up to 1/8192, and one is taken off (12,400 lines).
- **A lone line without a length**, a dot, is the same rectangle with a round or a
  square cap, as wide as high. With a butt cap it isn't painted, nor is one that is
  closed, written twice or beside another in the same path (3,000 dots).
- **Several lines** go into one bitmap in the path's order. In the row a line
  starts or ends in its level is added to what is there; in others the pixel
  gets the larger of the two and a quarter of the smaller, rounded.
- **A turn:** where a line is steep and the one before it flat, or the other way
  round, and both go to the same side and both up or both down, the second starts
  half a pixel earlier along itself. A closed path that comes back to its first
  line so has that half pixel drawn last, with the width across of a level line. A
  line without a length in between undoes this; a path that closes where it
  already is has no such line. (4,164 paths of lines, 2,848 with missing
  handles, ellipses and repeated points.)
- **Curves** are halved as a fill's are, and their lines drawn so.
- **The box:** nothing is painted beyond the pixels that the box of the
  points, half the width larger, touches.
- **In a PDF** a rectangle (`re`) is drawn round from the corner it is written
  from, also where its width or height is below zero. As a fill's it goes from the
  lowest corner, which gave other pixels at the corners of 21 images of our own.

Refused, as it isn't known:

- a thin stroke through a clip or a mask, or with a gradient;
- one that leaves the canvas (CoreGraphics cuts it there first; 86 of 300 differ);
- one under a transform that turns, if a pixel hangs on a last bit of its places,
  or if its width is a whole number of 1/65536;
- a line whose half width across is within 2/10,000 of a half, where that decides
  a pixel. Of 1,600 paths made to have such a line 52 were a level off, and
  none of the ways to find that number that were tried gives them all;
- a lone line along the pixels with its end from 1/256 to 1/128 short of a pixel's
  edge, which is drawn as if it were on it or not (105 of 296);
- a box with a side on a pixel's edge but for a rounding, if pixels beyond it
  would be painted;
- a closed path that turns back into a first line shorter than 0.35 pixels (2 of 4);
- a width from 1 to 1.0001.

Strict mode warns that a curve may differ by a level where one hangs on the last
bit of the curve's places. Of 5,000 own paths, most with curves, under
transforms that scale by 1.1 to 3.3, 6 had a level off, and it warns of all of
them, and of 1,421 that were right.

Whole images of our own, SVG and PDF, against Xcode's actool in the container, each
set drawn after the rules were pushed and compared once:

| Set (seed) | Same | Same, with a warning | Different | Refused |
| --- | --- | --- | --- | --- |
| 1,200 images (586841958) | 787 | 133 | 3, none with a warning | 277 |
| 1,200 images (2299543232), after the rule for dots | 811 | 102 | 0 | 287 |

The three were all a lone dot with a cap, which wasn't painted then. The rule for
it came from the 3,000 dots above, and shapes without a length, a width or a turn
were added to the generator before the second seed was drawn.

`crates/actool/data/thin_strokes.txt` holds 68 of the paths with CoreGraphics'
levels, and `tests/actool_vector/cases/thin-strokes` eight images with what Xcode's
actool makes of them, in the container; not yet confirmed on a Mac.

#### Storage

- **The PDF:** as CoreGraphics writes it (above, "Exact PDFs") where the
  page is within what this actool replays, else stored as it is, which
  CoreUI reads all the same.
- **The bitmaps' encoding:** where Xcode's choice between valid dmp2
  streams isn't established (tied palettes, compressed or not, a palette in
  strips), the encoder with the config takes one rather than refusing, for
  these bitmaps and the atlases holding them alone.
- **Their atlases:** packed next-fit, closed once their area reaches the
  cap, where the next image would fit in the closed atlas. Image sets of
  bitmaps refuse that case, as Xcode sometimes keeps adding a few more
  there. Next-fit gives Xcode's atlases in 296 of 300 catalogs of equal
  images (1x to 3x; the four others tall ones at 1x) and in 158 of 200 of
  mixed sizes at 1x. An app's 23 equal SVG icons, and its whole catalog,
  compile with Xcode's atlases.
- **Every other byte is Xcode's:** each rendition's key, name, flags, size,
  TLVs and storage, and the atlases' layout.
- **Tests:** `tests/actool_vector`, whose `exact.json` holds the hashes of
  what Xcode 27.2 wrote in eight runs: each case compiled strictly must match
  one. Xcode writes some catalogs with appearances in either of two orders,
  a different one from run to run, so those have two hashes. PDFs need the
  Mac's colour profile (above, "Exact PDFs"), and aren't checked strictly
  without it.
- **Supported:** per appearance and idiom (universal, the Mac's on macOS,
  or iPhone's and iPad's on iOS for both devices), one file without a
  scale or one per scale, on iOS, macOS, tvOS, watchOS and visionOS.
  PNGs at 2x or 3x beside one universal 1x vector image take their scales'
  places as bitmaps of their own; beside one without a scale, Xcode
  reports its error for bitmaps beside an image without a scale, and so
  does this actool. Other mixes of vector and bitmap images are refused,
  as are PDFs of more than one page and images under a point.

#### Images one per scale and other platforms

Eighteen probes on iOS, and their sets again on macOS, tvOS, watchOS and
visionOS:

- **The platform's scales:** 1x to 3x on iOS, 1x and 2x on macOS and tvOS,
  2x on watchOS and visionOS. A file at a scale the platform doesn't draw
  is ignored.
- **The Vector rendition** is the file at the highest of those scales
  (part 181, no scale). Preserved, each file is stored at its own scale
  (part 42), the 1x file even where the platform draws no 1x.
- **Each scale is drawn** from its own file, else from the 1x file, else
  from the highest scale's (a set of 2x and 3x SVGs draws its 1x from the
  3x one).
- **A file at scale `f` drawn at scale `t`:** a PDF at its size over `f`
  times `t` (a 32-point PDF at 3x drawn at 1x is 11 pixels); an SVG at its
  size times `t`, Xcode not dividing by `f` (a 64-point SVG at 2x is a
  128-pixel bitmap), with a slice of its size over `f` times `t`.
- **Device idioms** are keyed by idiom, the Vector renditions too: `iphone`,
  `ipad` and `car` on iOS, `tv`, `watch` and `vision` on their platforms;
  `mac` on macOS is keyed as universal. Which are left out, and which take a
  universal file's place, is as for PNGs ([Image sets](#image-sets)): a file
  at a scale its device doesn't have (an iPad's at 3x, CarPlay's at 1x) isn't
  read for any other scale either (212 probes, `device-vectors`). watchOS
  leaves out `watch` ones for an appearance.
  A universal file without a scale isn't replaced by a device's at 1x, nor
  the other way round.
- **Auto-scaled on watchOS**, a `watch` image beside a universal one of another
  scale or direction, or two `watch` ones by direction: Xcode draws the sizes
  of watch from both in some runs and from one in others, or from either of
  the two `watch` ones (27 sets, each compiled eight or ten times: these 14
  varied, the other 13 never). Drawn from both, or from the left-to-right
  `watch` one, with a warning.

### Symbol sets

A symbol set's SF Symbols template (`.symbolset`, an SVG made by the SF
Symbols app, template v.3.0), a glyph for each weight and size it has,
Regular-M among them or the three masters it's drawn from, on iOS and macOS. Xcode 27.2, 19 probe catalogs
(rectangles, tall and wide glyphs, a
glyph off its margin, absolute and relative path commands, curves and arcs,
two paths, two symbol sets, a symbol beside an image set, one 10 units
square, three to five glyphs of six weights and all three sizes), a real
one and the tests' four, deployment targets iOS 13 to 18
and 26 and macOS 14 and 26, then 150 catalogs of random glyphs. A symbol set
compiles strictly where Regular-M's drawing is of the kinds a [vector
image's](#vector-images-bitmaps) may be and no glyph has an arc with a
rotated ellipse, whose last digit isn't established; others need
`--config=relax_actool_vector`. Of the random glyphs' 300 compiles (iOS and
macOS), 286 were accepted strictly and Xcode's byte for byte, 12 refused, and
2 accepted with a pixel off, the random cubics' rate above
(`tests/actool_vector` symbol, symbol-small, symbols-and-image,
symbol-weights, symbol-margins, symbol-large, symbol-ties, symbol-clip,
symbol-version, symbol-version-forms, symbol-variable, symbol-beside-masters, symbol-guides, symbol-contents,
symbol-classes, symbol-layers, symbol-layers-cleared, symbol-layers-opacity, symbol-strokes, exact-symbols):

- **The glyphs.** The template's `Symbols` group holds a group for each
  glyph, named by its weight (Ultralight, Thin, Light, Regular, Medium,
  Semibold, Bold, Heavy, Black: glyph weight 1 to 9) and size (S, M, L:
  glyph size 1 to 3), such as `Black-S`. Xcode requires Regular-M (or three
  masters, below) and
  stores every glyph there is as it is, and only Regular-M is drawn, on macOS also Regular-L where there
  is one (44 catalogs of ours of one to 27 glyphs, iOS and macOS, compiled by
  Xcode's actool in the container on 2026-12-27; `symbol-large` and
  `symbol-margins` are the same on a Mac). Regular-M is drawn at the platform's small,
  medium and large sizes: 15, 17 and 20 points at 1x to 3x on iOS; 11, 13
  and 17 at 1x and 2x on macOS. A unit is the medium size over the
  template's font size, for every glyph whatever its size.
- **The guides.** The template's font size is a whole number, the distance from M's
  Baseline to its Capline over 0.704585, rounded: 100 for the SF Symbols app's 70.46.
  (111 symbols of ours in 1x catalogs through Xcode's actool in the container on
  2026-12-27, the sizes read from the stored metrics; 53 had M's guides near a half,
  which puts the number between 0.70458 and 0.70459. Within 1/100,000 of it is
  refused.) S's and L's guides give only their own glyphs' baseline and cap height.
  Xcode takes a guide of any kind, at the middle of its box, with its transform;
  strict mode reads level lines and paths, unmoved, and refuses others. All six are
  required.
- **Each glyph's SVG** (element 85, part 59, scale 1, layout 1017, flags 4, scale
  100, pixel format `SVG `): `<?xml version="1.0" encoding="UTF-8"?>`, a
  line feed, then `<svg version="1.1" viewBox="0 0 W H"><g id="s"
  transform="matrix(s 0 0 s tx ty)">` and the glyph's paths, `<path
  d=".."/>` each, then `</g></svg>` and a line feed. W and H are the paths'
  bounds times the unit s, and (tx, ty) moves the bounds' top-left corner
  to the origin. The bounds are of the paths' points and their curves'
  control points (a quadratic's own, and a smooth curve's reflected one),
  not of the curves themselves; an arc counts as the cubics it is drawn
  with, one for each 90 degrees from its start and one for the rest, their
  control points 4/3 tan(a/4) of a radius along its tangents (probes of
  each command, and of arcs of 90 to 200 degrees starting off an axis,
  circular and elliptical). Each command keeps its letter, absolute or
  relative, and its numbers are written as C's `%g` writes them, a negative
  zero as `-0` with a space before it (a number below zero has none). The
  bounds are measured in the template's own coordinates, the group's
  translation added, and scaled before they are subtracted, which decides
  `%g`'s ties. Stored with `DWAR` as an SVG layer is, LZFSE-compressed when
  that is smaller. Its TLVs: `0x3ec`, `0x3ee` 1, `0x3fa` (its metrics) and
  `0x3fb` (1, 0, 0). The metrics: 3, the medium size, then as floats the
  depth below the baseline (the lowest point times s, less the size's
  Baseline guide times s), its size's guides' distance times s,
  the template's version (below), then for the left and the right side each the
  margin times s and the medium size times 35/512; then, for a glyph that is drawn, 3 and each size's index and points (0 small, 1 medium, 2
  large), and for the others 0.
- **What a glyph holds** is written back: groups in groups, and each
  element's attributes by name, those SVG has before `data-` ones, a path's `d` as below and a
  `stroke-width` times the unit s. A group may be moved by `translate(x y)`, which is written as the
  matrix, or not at all. Xcode keeps colours, transforms, styles and other shapes, too. Strict mode reads
  groups and paths with an `id`, a `class`, `fill-rule`, `clip-rule`, clip-stroke
  keyframes, an opacity, and a fill and a stroke that are black or none, and refuses the rest, and a path with a fill, a
  stroke and an opacity below 1 (some levels off). The bitmap has a stroke at the width that is
  written, so scaled twice. A glyph's box is that of its paths with half the width of their strokes more on each side,
  unless the opacity is 0. One of the group of all glyphs, or above that, makes it larger in the same way and isn't drawn;
  a class's rule there does too, and an opacity of 0 above a stroke hides it (923 and then 806 templates). Both are refused.
- **Classes and style sheets.** A path's classes are written back, those that start with `SFSymbolsPreview` left
  out. A class's rule gives the path its fill, stroke, opacity and width, as attributes; of several classes the
  last one named counts, and the path's own attributes before them. A sheet after the glyphs
  doesn't do this, but is stored. Stored, in `<defs><style>` with every glyph, are the rules of the classes that anything in
  the template has, a guide or a note as well (13 kinds of place; one that only the groups of all glyphs or guides or
  something above them has is stored in some templates and not in others, so refused), and `.defaults`' always: sorted by name whatever its
  case, rules of one class merged, in each the properties SVG has, then the `-sfsymbols-` ones by name.
  Refused are rules for anything but classes, names that differ in case alone, properties whose place in a rule
  isn't known, classes that only something in `<defs>`, after the symbols or `Notes` itself has (stored in some versions and not in others),
  and attachments of clipped strokes, for which Xcode works out places. `0x3fb` is 1, the rendering intent of
  `Contents.json` (1 template, 2 multicolor, 3 hierarchical, 4 palette, 0 any other), and from version 3 on which kinds of
  layers the template's classes name (1 `multicolor-`, 2 `hierarchical-`, 3 both).
- **Monochrome layers.** From version 4 on a template's glyphs are drawn whole once for
  each `monochrome-N` class it has, which shows in their edges: with three such layers a
  level of 9 is 26. In a template with the three masters each such layer is one shape instead, its
  paths filled together by the nonzero rule, and the layers are drawn one over another in the order of their names as
  text (`monochrome-10` before `monochrome-2`). A path in two layers is in both, and one in none isn't drawn, unless
  there are none at all. A layer has the opacity its class's rule gives it, in a sheet after the glyphs too. With
  `-sfsymbols-clear-behind:true` it first takes away what's behind it, by its whole coverage: each level is d(255 - c)/255, rounded, plus
  c times the opacity in 255ths. Found from 30 and then 128 templates of ours whose layers cross; other
  classes' opacities, and versions 1 to 3, don't do any of it. `1`, `yes`, `TRUE` and `True` clear as `true` does, `0`,
  `no` and `on` don't; those, and opacities other than plain numbers from 0 to 1, are refused, in a late sheet too.
- **Edges in doubt.** A glyph can have a corner on its canvas' edge within the last bit of a
  tie between two 1/4096 of a pixel, where Xcode's sum may round the other way (a random template with masters,
  2026-12-28: a level of 224 at 3x and 20 points, 225 here). It is refused, or compiles with the warning that it may
  differ where the glyph is one cut off at its box. A glyph with a nearly level edge and one with a stroke along a
  curve (a pixel a level off in 5 of some 150) compile with that warning.
- **By version.** Everything strict mode accepts here (kinds of guides and margins, version texts,
  groups, attributes, masters and glyphs beside them, unused style sheets) was compiled by Xcode in templates
  without a version and of each from 1.0 to 7.0, 355 compiles in all, on 2026-12-28: 5 that Xcode refuses, too, and 350 the
  same bytes. A transform on the group of all glyphs or on what holds it moves them, one of a guide or its
  group the guide, and a stroke there makes their boxes larger; of two elements with a glyph's `id` the first counts, wherever
  it is, which is refused. So is any other attribute there but those seen to do nothing, and a transform in a `style` (214 more, in versions 3.0 and
  7.0, some in 2.0): `fill`, `opacity`, `class`, `display`, `clip-path` and the others `above` lists, and on
  the root its size and view box.
- **Strokes of guides.** A stroke that shows makes a margin guide's path or rectangle wider by half its width on each side,
  and a `<line>`'s doesn't; of the level guides Xcode takes the upper edge, stroke and all, so that strokes
  count where only some of them have one (555 compiles, without a version and in 1.0 to 3.0 and 7.0). Fills, dashes, caps,
  `display` and `visibility` of a guide do nothing, nor does a stroke whose opacity is 0. Of a guide's stroke, width and
  opacity a `style` counts before an attribute, and that before a class's rule (192 compiles).
- **The version** is the number in the text whose `id` is `template-version`
  (`Template v.5.0`), as the SF Symbols app writes it, and 0 where no element has
  that `id`, whatever the text says. Design tools write it otherwise, and Xcode takes
  the element's whole text, whichever `<tspan>`s it is split into and whichever groups
  it or the whole template is in; where the `id` is another element's (the text's outlines, a
  group, a `<desc>`), the version is 0, whatever a text beside it says (128 templates of ours,
  compiled by Xcode's actool in the container on 2026-12-27; then 240 random ones of a
  new seed, chosen after the rule was pushed: 210 the same, and the 30 refused are
  refused by Xcode as well). 1.0 to 7.0 are read, and anything else is
  refused (`symbol-version-forms`).
- **Margins.** A glyph's guides are those named after it (`left-margin-Black-S`), or
  else Regular-M's, Regular-S's, or those of no name (`left-margin`), in this
  order; where there are none of these, the metrics have the medium size times
  35/512 instead, and from version 3 on Xcode refuses the template. From version
  2 on a margin is the distance from the guide to the glyph: on the left from
  the guide's left side to that of the box of the glyph's points, on the
  right from the box's right side to the guide's left side, negative where they're
  the other way round. The glyph is the one the guides are named after (Regular-M
  for those of no name), and the glyphs that have none of their own take its
  margins as they are; Xcode refuses guides of a glyph that isn't there. In
  version 1, and without one, a margin is the guide's width instead: 0.5 for a
  line, however wide its stroke, and a rectangle's or a path's own. One of no
  width counts from version 2 on (40 more compiles). (120 catalogs of
  ours without a version and 46 with one, compiled by Xcode's actool in the
  container on 2026-12-27; `symbol-margins`, `symbol-version`.) A pair with one
  missing or of a kind not probed is refused.
- **Masters in versions 1 and 2.** Ultralight-S, Regular-S and Black-S are glyphs as any
  others there, each stored as it is, and Regular-M is drawn as itself (120 random templates of
  those three, Regular-M and up to 23 others, on iOS and macOS: all the same).
- **Between the masters.** From version 3 on Xcode takes a template of
  Ultralight-S, Regular-S and Black-S for one it can interpolate. It stores the
  three as they are, their metrics starting with 7 instead of 3, Regular-S's with the
  point sizes, and draws Regular-M, and on macOS Regular-L, from them. Black-S
  has no part in those two: each point of theirs is Regular-S's and a share of the way
  to Ultralight-S's, times 1.276 for M (the share 0.15579937 / 0.8556) and 1.647
  for L (0.42526 / 1.15). The paths are filled as one, by the nonzero rule
  whatever theirs is, not clipped to the glyph's size, and drawn however thin. How it
  was measured, all from the outputs of Xcode's actool in the container on
  2026-12-27 for templates of ours: the shares from the margins Xcode
  interpolates for further glyphs beside masters whose own are up to 1e8 units and
  all but cancel, 12 digits, which those fractions have; the drawing from 850 random templates in
  three sets. The first set of 300 after the rules were written had 54 wrong, 51 of them for the
  fill rule; the next 9, four without a warning.
  What was left were two things, neither of them a rule for the drawing, which strict mode now
  refuses template by template. The lowest or leftmost point lies on the canvas' very
  edge, and Xcode has it a last bit outside in some templates, where the canvas
  cuts it: 1,526 simple templates chosen for showing it have the lowest
  outside in 39% and the leftmost in 69%, and of 21,752 orders of the arithmetic, fitted on half
  of them, none told the other half better than always giving the more frequent side. So strict
  mode draws the glyph with its points a last bit further to each side, and
  refuses it if a pixel changes. The other is a cut in doubt, refused as in any
  glyph. Of the 850, 787 are now the same, 3 differ in a last digit with the warning for it, and
  60 are refused. Then 600 templates of a new seed, chosen after the rules were pushed and
  compared once: 533 the same, 1 different with that warning, 66 refused.
  Refused, too: outlines that don't correspond (another number of paths, points or
  kinds of curve: Xcode draws some of these and leaves others without bitmaps),
  arcs, a path in a group of its own (drawn at another size), and margin guides for only
  some of the masters (`symbol-variable`).
- **Glyphs beside the masters**, in the same templates. Each is stored as it is, its
  metrics starting with 7 as well. Regular-M and, on macOS, Regular-L are drawn from the
  template's own where it has them and are interpolated where it doesn't; each one that
  is there lists the point sizes, and Regular-S lists them if one is missing. A
  template's own are drawn as the interpolated ones are: their paths filled as one by the
  nonzero rule, not clipped, however thin. Margins: a glyph's own guides, or
  Regular-M's for all where those are the only ones. Where each master has
  guides and the others have none, theirs are interpolated and the usual margins beside them are 1.276 or
  1.647 times as large. The shares of Ultralight-S and Regular-S, Black-S having what is left:

  | | Ultralight | Regular | Black |
  |---|---|---|---|
  | S | 1, 0 | 0, 1 | 0, 0 |
  | M | 1.3627863415306, -0.0867863415306 | 0.2323515616, 1.0436484384 | -0.0062334424186, 0.1129001090852 |
  | L | 1.8699158466196, -0.2229158466196 | 0.6090462783, 1.0379537217 | 0.0263460336781, 0.4244872946219 |

  The weights between are on the line from Regular: Thin 24/31 and Light 1/3 of the way to
  Ultralight; Medium 0.18, Semibold 0.318, Bold 0.5 and Heavy 0.764 of the way to
  Black, but Heavy-S 1 - 0.22422 / 0.95; and in L that line goes to
  -0.0263460336781, 0.4771793619781, not to Black-L's own. Measured from the margins alone: with 24 further
  glyphs beside the masters and one master's margin a million units, then two of 1e8 that all but
  cancel (the table gives all 72 first values to 4e-11). The drawing and the metrics are from 300
  templates of ours, whose first 60 were of plain shapes only and didn't show the fill rule (Xcode's
  actool in the container, 2026-12-27). Then 240 templates of
  a new seed, chosen after the rule was pushed and compared once: 230 the same, 10 refused for a
  point or a cut in doubt (`symbol-beside-masters`).
- **A point on the edge of its box.** A glyph's outermost points are on the canvas' edge but for
  a rounding, and whether Xcode has one inside or just outside isn't known (the interpolated ones,
  above). In a glyph of the template's own it changed two pixels by one step of 255 in 1 of 800 random
  templates; strict mode warns where moving such a point by a last bit changes a pixel (4 of the
  800, three of them the same as Xcode's). In 5,220 random templates such a move changed pixels by one
  step in 21 bitmaps and by two in one, by no more in any.
- **Regular-M's bitmaps:** one per size and scale (part 181, `dimension2` 0 to 2 for
  small to large), each `ceil(W x points x scale / medium)` by the same of
  H, computed in doubles. They are grey with alpha (GA8) whatever the
  glyph, flags 4, and packed as image sets' images are, into atlases of
  their own keyed with the deployment attribute 5, beside other symbols'
  bitmaps. Equal areas are taken in the order of the attributes in
  the platform's key format (below): on macOS by identifier, then the
  smaller size first, and on iOS by size, then identifier; and Regular-M
  before Regular-L, whichever is first in the template (136 catalogs of ours
  of up to seven symbols, compiled for iOS, macOS and watchOS, 364 times in
  all, by Xcode's actool in the container on 2026-12-27, each the same;
  `symbol-ties`). Their links name the SVG's file
  and have a layout of 0 as their own.
- **Regular-M's drawing** takes the template's own numbers, not the rounded
  ones of the SVG stored, at points times scale over the medium size, from
  the glyph's height down, so the slack is at the top as in any SVG. It is
  clipped to the glyph's own size with antialiasing: each side of the clip is
  rounded to 1/256 px and its coverage taken times 255/256, truncated; the two
  axes' product over 255 is truncated, and so is a pixel's coverage times the
  clip's over 255. CoreGraphics' own `clip(to:)` gives the same. The canvas
  ends with the last pixel the rounded clip touches: where the glyph goes less
  than 1/512 px into another, its outline is cut at that one's near side, which
  can change a pixel elsewhere along the edges it cuts by a level
  (`symbol-clip`; found from four symbols of 1,200 random ones, and 6 of 900
  others are drawn otherwise for it). Before that was known 2 pixels of about
  1.7 million were off along the sides of random clips; those weren't drawn
  again since. A lone rectangle takes
  the clip on each axis first, then multiplies the axes (3 off of about
  182,000 edge pixels).
- **Their keys** add the deployment (5), glyph weight and glyph size
  attributes (the bitmaps' 4 and 2: Regular-M's), and the key format orders them as the
  platform's does: on iOS 7, 13, 12, 15, 16, 26, 27, 9, 25, 17, 1, 2; on
  macOS 7, 13, 1, 2, 3, 17, 9, 11, 12, 25, 26, 27. Its facet is element 85,
  part 181, its identifier and the deployment.

**Thin glyphs are blank.** Xcode draws nothing for a glyph under a point wide or
high at the medium size (5.9 of the template's units on iOS, 7.7 on macOS): its
bitmaps are there but empty, at every size and scale, and so are strict mode's.
In 1,316 compiles of random symbols, on both platforms, those up to 0.9997 points
were empty and those from 1.0010 on drawn. In the first untouched check below,
all 215 such compiles are blank in both, the nearest 0.9979 and 1.0014.

**Ties are warned of.** Where a glyph's width, height or offset is exactly
halfway between two numbers of six digits, the last bits of the arithmetic
decide the last digit written, and this actool's aren't always Xcode's: a height
of 13.97655 is 13.9766 in Xcode's file and 13.9765 in ours. 44 of the 500 random
symbols had such a number and one of them differed, 1 in 500 of all. The bitmaps
are the same either way.

**Rectangles are warned of.** In a symbol with a path of rectangles alone, a
pixel at a corner, or those along a side, can be one step of 255 off Xcode's: in
13 of 1,465 accepted compiles of the last set below. All 13 have a point partway
along an upright side (13 of 55 lone rectangles written so; of 47 with one along
level sides only, none), which makes the path no rectangle to CoreGraphics either; the rule
for those isn't known. Two others are:

- A path's own additions can leave the glyph's left side 1e-16 each way of the
  canvas' edge. Xcode doesn't draw such a rectangle as one, nor does this actool.
  Which side of the edge an end is on takes the glyph's numbers through one
  matrix, `(unit · k) · x + left · k`. All 18 such bitmaps of 3,124 of random
  rectangles are Xcode's this way.
- A path that draws its last side back to the start (`h30v-20.4h-30v20.4z`) can
  end 1e-15 of a pixel off it. The two points are one where both round to the
  same 1/4096 of a pixel, of those drawn, so after scaling; else the path is no
  rectangle. The same goes for a corner given twice. CoreGraphics drew so each
  of 270,714 rectangles with such a point in one place, and Xcode 27.2 all of 72
  images with a last point 1e-7 to 1e-4 of a pixel off the first at 1x, 2x or 3x.

These two are all strict mode compiles without being sure, as refusing them would
refuse many symbols that are right. It prints one warning for each such symbol,
naming it and what may differ.

**Three untouched checks:** random symbols compiled by Xcode 27.2 for iOS and macOS
once the rules were fixed, and compared once, each set then used to find what was
wrong in it.

| Set | Accepted | Wrong | Before these rules |
|---|---|---|---|
| 900, rectangles written seven ways, a third thin | 1,697 | 1 | 2 of 1,437 |
| 900, rectangles' sides near pixels' edges | 1,628 | 18 | 33 of 1,658 |
| 900, rectangles written ten ways, some of several | 1,465 | 13 | 71 of 1,347 |

The one was a rectangle with three sides nearly on pixels' edges, refused since
([vector images](#vector-images-bitmaps)); the 18 were paths that draw their last
side, right since; the 13 are those above. None of the 32 has a tie, and all 299
accepted compiles with one are right. The last column is this actool as it was,
wrong of accepted: it refused glyphs under 1.1 points and knew neither rule for
rectangles.

Refused, not established: guides that aren't level lines, two glyphs of one weight and size, glyph elements other than paths
with only their data, attributes on the glyph group beyond a translation,
more than one symbol or an idiom other than universal in a set, keys other
than `info` and `symbols`, tvOS, watchOS and visionOS, symbols beside images
with a `dimension1` or a gamut, and an atlas of symbols past the first.

### Texture sets

A texture set (`.textureset`, a Metal texture: Xcode's Metal Game template
has one) of a single universal mipmap set with only its base level, a PNG,
on iOS and macOS. Xcode 27.2, the template and 10 probe catalogs (16 by 16,
20 by 12, 8 by 8 and 1024 by 1024; each origin and interpretation, no
properties, opaque and translucent) and the tests' two. The description,
keys and storage are byte-identical; the smaller levels and the ASTC levels
are this actool's, so a texture set is compiled only with
`--config=relax_actool_texture` (`tests/actool_vector` texture,
texture-kinds):

- **For each GPU family:** on iOS, for none and for `graphics` 1 and 2 (an
  attribute that follows `dimension2` in the key format and that BITMAPKEYS
  tracks); on macOS, for none. Family 2's levels are ASTC 4x4, the others'
  RGBA8.
- **Its description** (element 41, scale 1, its identifier and family;
  layout 1007, flags 0, the base level's size, scale 0, `BGRA`, colour space
  1, named after the set): `0x3ec`, `0x3ee` 1 and `0x3f6` (0, the
  interpretation: data 0, non-premultiplied colours 1, colours (the default)
  2; then 1 when every pixel is opaque, else 0). Its payload: `RTXT`, 0,
  Metal's pixel format (RGBA8Unorm 70 for data, RGBA8Unorm_sRGB 71 for
  colours; ASTC_4x4_LDR 204 and ASTC_4x4_sRGB 186 for family 2), 1, 1, a
  16-bit 1 and the number of levels, then each level's key: its length, 0,
  the key's attribute and value pairs by attribute, and 0.
- **Its levels** (part 181, `dimension2` the level after the base; layout
  1008, flags 0, the level's size, scale 100, `BGRA`, colour space 0, named
  after the PNG): `0x3ec`, `0x3ee` 1 and `0x3ef`, the bytes in a row (4 a
  pixel, or 16 a block of 4). Each side is halved, rounded down, to 1 by 1.
  Rows are in the PNG's order for a bottom-left origin (the template's) and
  flipped for a top-left one; data is stored as it is, non-premultiplied
  colours as they are but for a colour conversion, colours premultiplied.
  Under 1024 pixels a level is stored raw (MLEC method 0); from there an
  RGBA level as other bitmaps are (one LZFSE stream under 16 KiB, version
  0; chunked from there, version 1), and an ASTC level in one stream.
- **Its facet:** element 41 and its identifier. It doesn't count toward the
  catalog's appearances.

What this actool does instead of Xcode: its smaller levels average the area
each pixel covers, where Xcode's filter isn't a plain average (0, 30, 0 and
30 make 13; opaque alpha comes out 254) and its colours go through a
conversion; its ASTC is a plain encoder (one partition, RGBA endpoints at 8
bits along the block's principal axis, 2-bit weights on a 4x4 grid), where
Xcode's encoder chooses otherwise.

Refused, not established: textures for an idiom or a device, more than one
texture, mipmap levels given rather than generated, cube and array
textures, images other than PNGs, other properties, tvOS, watchOS and
visionOS, and textures beside an atlas's `dimension1`, a gamut or symbols.

## Data sets

A data set's file (one, universal, with its `universal-type-identifier`) is
a rendition keyed as an image set's at scale 1, with a facet as an image
set's: layout 1000, flags 0, no size, scale 100, pixel format `DATA`
(stored `ATAD`), colour space 0, named `CoreStructuredImage`. Its TLVs are
the composition, 0x3ed (the identifier's length with its NUL, 0, then the
identifier and a NUL) and 0x3ee 1, and its payload the file as `RAWD`
(version 0, length, bytes), whatever its size. A catalog of data alone has
no appearance table. Several files or other idioms are refused (eight
probes).

The image of a file named `.png`, in any case and whatever its type identifier,
is also packed into the catalog's 1x atlases with the image sets', though
nothing links to it there: an app reads the file, and those pixels are never
used. An image too large to pack, or alone in its group, adds nothing, nor does a file
that isn't a PNG inside, nor other extensions (`tests/actool_catalog/cases/
SD002` and `SD003`). A small PDF and a HEIC add something too and are refused.

Without a type identifier Xcode records the one the Mac's type database
gives the file's last extension, whatever its case, lowercased (`.drawing`
is `com.apple.drawing`, `.tar.gz` gzip's, `.PNG` `public.png`). That
database holds what macOS and Xcode declare, but also what installed apps
do: on one Mac `.dat` was a game's type. This actool knows the 705
extensions macOS 27 and Xcode 27.2 declare (CoreTypes' and their
frameworks' declarations, each compiled by Xcode and kept where its
answer is that declaration; `data_utis.rs`) and refuses others. A file
without an extension is `dyn.age8u`, the dynamic identifier for an empty
extension: `dyn.a` and the bytes of `1=<extension>` five bits at a time,
most significant first, in `abcdefghkmnpqrstuvwxyz0123456789`
(`dyn.age81u8p4` for an unclaimed `xyz`). `tests/actool_catalog/cases/
data-set-types`.

## macOS catalogs

For macOS (`--platform macosx`), image, colour and data sets compile as for
iOS, renditions and all, but for:
- the key format: appearance, localization, element, part, size,
  identifier, then dimension1 and dimension2 when something uses them,
  layer and scale (no idiom or subtype);
- the appearances, numbered and named as macOS has them: Any 0
  (`NSAppearanceNameSystem`), Dark 1 (`NSAppearanceNameDarkAqua`), high
  contrast 3 (`NSAppearanceNameAccessibilitySystem`), dark high contrast 6
  (`…AccessibilityDarkAqua`), Light 8 (`NSAppearanceNameAqua`) and light
  high contrast 9 (`…AccessibilityAqua`), atlases' links included. The
  table holds those used, System only when an image or colour has no
  appearance (data never has one), and is left out when nothing has one;
  an Icon Composer document's always holds System, Dark, Aqua and
  `ISAppearanceTintable`;
- the idioms: a `mac` image or colour takes its scale and appearance from a
  universal one, and the other idioms' are left out (a set of iPhone images
  alone compiles to nothing).

Xcode takes either of a `mac` and a universal image for one scale and
appearance when one names its scale and the other doesn't, from run to run;
this actool refuses them. An app icon set `--app-icon` names whose images
are all for other platforms is an error, as it is for Xcode ("did not have
any applicable content"); one without images compiles to nothing.

Targeted catalogs (colours in every space and appearance, data, images at
each scale, translucent, grey, template, packed, several atlases, by idiom)
and random ones made after the rules were written, of up to six image,
colour and data sets each: every one of them matches Xcode's (byte for
byte, or but for the appearance blocks' order) or is refused, the most for
Xcode's own error below (Errors Xcode reports), the others for the reasons
above or elsewhere here (dmp2 encodings, data without a type identifier);
the last 150 random ones needed no change. Beside Visor's Icon Composer
document, 112 catalogs: 102 Xcode's (its flattened images aside), 10
refused as above. `tests/actool_catalog` keeps a sample with Xcode's output
(or its error), and `tests/actool_icon` two beside the document.

## watchOS, tvOS and visionOS catalogs

Image, colour and data sets compile for watchOS, tvOS and visionOS as for
iOS, keys and appearance numbers alike, and symbol sets for watchOS, but for:
- the idioms: `watch`, `tv` and `vision` images and colours take their
  scale and appearance from universal ones, as macOS's `mac` ones do, and
  keep their idiom in their key (5, 3 and 8); other idioms are left out;
- the scales: 3x images are left out, whatever their idiom (macOS's too),
  and watchOS's and visionOS's own images at 1x (universal ones at 1x, and
  their own without a scale, are kept). A catalog whose only images were 3x
  ones is refused: Xcode writes an empty Assets.car of a key format of its
  own;
- the appearances: watchOS keeps only images and colours without one;
  visionOS leaves out its own `vision` ones for dark or light (high
  contrast kept), universal ones keeping theirs;
- visionOS's CARHEADER: schema version 1, key semantics 4, as for its
  image stacks.

The appearance table, for these and iOS, holds the appearances images and
colours use, Any only when one has none (a dark image alone gives Dark
alone; this corrects an earlier rule that always added Any).

### What only watchOS has

- **`screen-width`** gives a `watch` image a subtype: `<=145` 320, `>145` 384,
  `>161` 340 and `>183` 390. Xcode leaves an image with any other value out,
  with a warning (24 tried); one on a universal image is refused here. Of two
  images for the same width the first is kept, with a warning, which is
  refused here. Each subtype has atlases of its own. Colour sets ignore it.
- **`auto-scaling`** (a property of an image set, `auto`) draws a vector image
  for every size of watch: its size at 2x, times 0.91 for subtype 320, 1 for
  340 and 384, 1.1 for 390, 1.06 for 430 and 1.19 for 484 and 502. An SVG's
  sizes in pixels are rounded up, a PDF's to the nearest. Each has a slice of
  the size it isn't scaled to. Sizes with an image of their own are left out.
  A PNG in the place of a `watch` PDF's 2x bitmap leaves no other size.
  Other platforms ignore the property, and PNGs do.
- **Xcode's own output varies** for an auto-scaled set with a `watch` vector
  image for any size and another for one size: the remaining sizes are drawn
  from the first in some runs and from the second in others. (Eleven random
  catalogs, each compiled three times: all 33 outputs are what this actool
  writes with one of the two choices.) This actool always draws them from the
  first, and warns. With images for single sizes only it is refused.
- **Vector images of single sizes** stand beside one for any watch, which
  replaces a universal one.
- **Symbols** are drawn at 2x only, one bitmap of the medium size at a true
  size of 16.08778 points (17 times 0.94634), listed as 17.

A PNG beside a PDF without a scale takes its scale's place, on iOS too;
beside an SVG without one Xcode reports an error.
Of a universal PNG and a `watch` one at a scale, only the second counts.

Three sets of 300 random watch catalogs (a third of them or more with icons),
each chosen after the rules before it were pushed, and compared once:

| | The same | Differ, without a warning | The same, with a warning | Differ, with a warning | Refused |
| --- | --- | --- | --- | --- | --- |
| first | 236 | 1 | 40 | 15 | 8 |
| second | 239 | 1 | 38 | 13 | 9 |
| third | 240 | 1 | 37 | 11 | 11 |

The first two silent differences were rules, corrected since: a PNG in the
place of an auto-scaled PDF's bitmap, and what a resizable image's greyness is
taken from. The third was a universal PDF's drawing, of a thin
polygon with a near-level edge ("Near-level edges" above): strict mode warns of
it now, and of no other in these sets. The rule behind it is open. The ones with a
warning that differ are Xcode's own choice above, but for one that also had the
second's greyness: with the other choice, made set by set, this actool now
writes Xcode's output for every one of them.

`tests/actool_catalog`'s `watch-*` cases show each, for the simulator and a
device.

### Probes

Probes of each rule, then 220 random catalogs per platform made after them
(the last 120 per platform with 3x images among them): every one Xcode's
or refused, none differing. `tests/actool_catalog` keeps samples for each.

## Errors Xcode reports

rules_apple fails a build on every error, warning or notice actool reports
but for a few it lets through (a 1024x1024 icon for App Store, an image
used by several sets, launch images' deprecation). So where Xcode reports
one, this actool must refuse, or a Linux build would pass where a Mac's
fails. The one found among every probe and random catalog here: an image
set with an image without a scale (Any) and images with one, which Xcode
reports for iOS, macOS and tvOS whatever their idioms and appearances, and
for watchOS and visionOS for some sets only (by a rule not established);
this actool refuses every such set, with Xcode's message. For iOS and tvOS
an iPad or TV image at 3x and a vision image at 1x don't count as images
with a scale: of 80 random sets of two to four images (idioms, scales,
dark or not), Xcode reported the error for exactly the 50 with an image
without a scale and another counting, on both platforms. Other exemptions
the data allows (a Mac or watch image at 3x, a watch one at 1x) didn't
decide any set and aren't assumed. The comparisons
check Xcode's diagnostics (`tools/xcode_equivalence.py`'s
`actool_diagnostics`), and `tests/actool_catalog` keeps Xcode's error for
the cases it reports one.

## Launch images

A launch image set (`.launchimage`) compiles to nothing unless
`--launch-image` names it: a catalog with one and an image set gives the
same Assets.car and partial Info.plist as the image set alone. The named
set's images go into the bundle as files, copied byte for byte, and the
partial Info.plist lists them under `UILaunchImages`. Observed with 13
catalogs, four of them from the corpus:

- An image's name is the set's, then `-` and its minimum system version
  without the dot (7.0 is `700`, 8.0 `800`), then what tells it apart: an
  iPhone's 4-inch (`retina4`) image `-568h`, 4.7-inch `-667h`, 5.5-inch
  `-Portrait-736h` or `-Landscape-736h`, the 3.5-inch one nothing; an
  iPad's `-Portrait` or `-Landscape`. The file adds `@2x` or `@3x` and,
  for iPad, `~ipad`: `LaunchImage-700-568h@2x.png`,
  `LaunchImage-700-Landscape@2x~ipad.png`.
- `UILaunchImages` has one entry per name, in the set's order of their
  first image: `UILaunchImageMinimumOSVersion`, `UILaunchImageName`,
  `UILaunchImageOrientation` (`Portrait`, `Landscape`) and
  `UILaunchImageSize`, the portrait size in points (`{414, 736}` for
  both 5.5-inch images, `{768, 1024}` for iPad's).
- Images for devices the build doesn't target are left out; slots without
  a file are Interface Builder's alone.
- A set without a single image gives an iPhone build an image Xcode makes:
  a black 640x1136 `-700-568h@2x`, written as Xcode writes the simulator's
  icons (see Simulator PNGs), with its entry. A set whose only images are
  for iPad gives an iPhone build nothing.

Refused: other system versions and subtypes, tvOS launch images, extents
other than full screen, and images other than PNGs.

## Sticker icons

A Messages extension's icon set (`.stickersiconset`) compiles only when
`--app-icon` names it; otherwise the catalog is as without it. Named, for
iOS 14 on, Xcode keeps only its 1024x768 App Store image (`ios-marketing`):
an image rendition of the `marketing` idiom (6), its file's name, flags 0
(no template rendering intent, unlike an image set's), stored on its own,
the set's name as an image's facet. The partial Info.plist gets
`MSMessagesExtensionStoreIconName`, the set's name. A catalog of only
the icon has no appearance table; an image set beside it brings one. A set
naming no files, as Xcode's template makes it, compiles to nothing, the
Info.plist key included. iOS 11 keeps three of the images, which this
actool refuses, as it does targets below 14 (four probes, three of the
corpus's catalogs).

## Complications

A watch complication set (`.complicationset`) compiles to nothing for
every platform, its image sets' images too: Xcode 27.2 leaves out
rules_apple's complication set of three circular images for iOS, tvOS,
watchOS and macOS, beside an image set compiled as alone; one whose image
sets name no files, as Xcode's watch app template makes it, gives no
Assets.car and an empty partial Info.plist for a catalog of nothing else
(two of the corpus's catalogs).

## The file rules' untouched check

What kinds of asset compile for which platform, components as numbers, grey
profiles and gammas beside profiles (above) were found from 121 catalogs of our
own and a learning set of 150 random ones, compiled by Xcode 27.2 in the Linux
container. Then 500 more were drawn from a seed chosen after the code was
committed, and compared once: 125 of PNGs with profiles, gammas and
chromaticities, 124 of colour sets, 69 of several macOS app icon sets, 28 of
iOS's, 86 of tvOS image stacks and 68 of icon families. 498 compiled as Xcode
does (17 to nothing, as Xcode's do; in 36 only the appearances' names are in the other order,
which Xcode's own runs vary), 2 were refused, for an `sRGB` chunk beside a
profile, and none differs. Rarer cases can remain.

## Image stacks

tvOS brand assets that `--app-icon` doesn't name are left out, for every
platform: the Assets.car is the same as without them (a catalog of nothing
else compiles to nothing). So are visionOS solid image stacks on the other
platforms; visionOS compiles every one, named or not, and the partial
Info.plist names only `--app-icon`'s. Whatever stands beside a stack (image and
colour sets, more stacks, for visionOS an iOS icon set, which it ignores)
compiles as without it: 528 random catalogs for tvOS and visionOS and 250 for
all five platforms (`brand-stack-images`, `brand-stack-unnamed`,
`solid-stacks-images`).

Xcode checks every stack first, though, on every platform and whether or
not `--app-icon` names it: a stack listing fewer than two layers is an
error, "The image stack “Icon” must have at least 2 layers." (for visionOS,
"The visionOS App Icon “Solid” must have at least 2 layers."), which fails
rules_apple's build. That covers a stack at a catalog's top level and one in
brand assets that their Contents.json doesn't list. It counts the layers
listed: two without images are no error. This actool reports the same
error (16 probes on iOS, tvOS and visionOS; tests/actool_catalog's
brand-stack-one-layer and solid-stack-one-layer). 
A stack outside brand assets compiles for tvOS whether or not anything names
it, as one of theirs does, at 1x or at 1x and 2x and as large as its back layer.
The size measured is 400x240. Its radiosity image at 2x has a margin, blur
radius and sigma twice as large and as many cells. For iOS and macOS it
compiles to nothing (`tv-image-stacks`, `tv-image-stacks-beside-icon`,
`tv-stack-clear-back`). Refused: other sizes and scales, other platforms, and
one that `--app-icon` names.

Two more errors are of a stack's last layer with an image, again on every
platform and for stacks that don't compile: its image must fill the stack
exactly ("The last image stack layer with content, “Back”, must exactly fill
the image stack. …") and be opaque ("… must be a fully opaque bitmap. The
pixel at position (258, 0) has an alpha value of 51.", the first pixel of the
lowest alpha). For visionOS's it says "visionOS App Icon Layer" and its size is
512 pt square. Of a layer's images at several scales only the lowest scale's is
checked (13 probes), and one without a scale is 1x. Of 250 random catalogs on
five platforms and 528 for tvOS and visionOS this actool refuses every one that
Xcode reports (`brand-stack-clear-back`, `brand-stack-small-back`).
A layer that names no image but holds a file is refused: Xcode counts the file
in some of its checks.

tvOS brand assets' primary app icon (an `.imagestack` of
`.imagestacklayer`s, one 1x tv image each, on a 400x240 stack) and
visionOS's `.solidimagestack` (`.solidimagestacklayer`s, one 1024 px
reality image at 2x each). The partial Info.plist's
`CFBundleIcons.CFBundlePrimaryIcon` is the stack's name, a string.

Facets: the stack (element 85, part 181, its identifier) and each layer as
`Stack/Layer/Content` (tvOS: element 85, part 181; visionOS: element 41,
part 181 and idiom 8), sorted by name. Key format: tvOS's is iOS's without
dimension2; visionOS's has dimension1 instead. `CARHEADER`'s schema version
and key semantics are 2 and 2 for tvOS, 1 and 4 for visionOS; platforms
`atv` and `vision`, CMPhoto 218.

Renditions:

- the stack (scale 1, no idiom, part 181, `ATAD`, layout 1002 for tvOS and
  1018 for visionOS, the stack's size in points, named `Contents.json`,
  payload `DWAR` and 8 zero bytes). TLV `0x3f4` lists the layers back to
  front: a count and a zero word, then per layer a zero word, x, y, width
  and height in points (layers centred), a zero word, opacity 1.0, 16 and
  its image's key ((attribute, value) element 85, part 181, identifier,
  then 4 zero bytes). `0x3fc`, `0x3fd` and `0x3fe` are a count and a zero
  word, then per layer 8 zero bytes, `01 00 00 00` and a zero byte; 20
  zero bytes; and 12.
  `0x3ed` is the UTI `public.layeredimage` (its length with the NUL, a
  zero word, the string);
- each layer's image (layout 12, flags 16, `dmp2`, named after its file). One
  whose pixels are all grey, whatever its PNG's colour type, is stored in grey
  as an image set's is, and is opaque when its pixels are; ported tools up to
  0.0.179 stored one from a colour PNG in colour, without a warning
  (`brand-stack-grey-layer`, `solid-stack-grey-layers`);
- the flattened composite (part 208, layout 0,
  `ZZZZFlattenedImage-{scale}.1.0-gamut0`, LZFSE chunks, `MLEC` version
  3): the layers composited back to front, source over in premultiplied
  8-bit with `(d * (255 - a) + 127) / 255`;
- tvOS: the radiosity image (part 209, layout 0,
  `ZZZZRadiosityImage-1.0.0`, 480x320, `MLEC` version 0 method 6: width,
  height, 32, the float 0.7255511, then 15x10 cells of 16-bit signed
  BGRA);
- visionOS: per layer two textures, dimension1 1 and 2, each a descriptor
  (element 41, no part, layout 1007, named after the layer's facet:
  `RTXT`, 0, a Metal pixel format, 1, 1, 1 and 1 (16-bit), the key's
  length and a zero word, then the key element 41, part 181, dimension1,
  scale, identifier, idiom, in that order, and 4 zero bytes) and its data
  (part 181, layout 1008, colour space 0, LZFSE chunks, `MLEC` version 1).
  Level 1 is R32Float (55): each pixel centre's distance to the layer's
  edge, for an opaque layer. Level 2 is RG8Snorm (32): a direction towards
  the nearest edge.

The direction texture of an opaque 1024 px layer is the same for every
such layer, whatever its pixels. It is the unit directions to the nearest
edges (45 degrees where two are equally near; each component zero within
2 px of the top and left edges and 1 px of the bottom and right edges
across it) smoothed by a nearly Gaussian kernel (sigma about 2). Fitted
kernels leave a few thousand values one unit off, so actool rebuilds it
from tables measured from Xcode's output instead: the ramp across an edge
(7 values, a pixel narrower at the bottom and right), the profile across
a diagonal (19 values), and the 233 pixels at the corners and the centre
where they don't compose (using the texture's symmetries). That
reproduces it byte for byte.

The radiosity image, traced through Xcode's own calls (a logging library
in actool's agent, 2026-12-07) and measured on 487 stacks: on a 480x320
canvas, the composite's lower two thirds (rows from a third of its height)
40 px in from the left and the top, each premultiplied channel blurred
across and then down by `vImageConvolve_ARGB8888` with a Gaussian
(`exp(-d^2 / 800)` for d from -40 to 40, as weights of `16384 * g / sum`
rounded down, divisor 16384, zero beyond the canvas: each pass
`(sum + 8192) >> 14` and at most 255; this actool's blur reproduces vImage's
output byte for byte). Then each row becomes single-precision floats
(`vImageConvert_Planar8toPlanarF`, 0 to 255) and each 32 px cell is a
bicubic sample of its 4x4 blocks of 8 px: the rows are accumulated top to
bottom with fused multiply-adds (`vDSP_vsma`, one per pixel row into one
accumulator per column) at the weight of the row's block, then the columns
left to right the same way, times 64, truncated to 16 bits. The weights are
Xcode's single-precision constants 0.224975064 and -0.162475064 per pixel
(1.7998005 and -1.2998005 per block of 8: a Keys cubic with a = -10.4 at
1.5 and 0.5, as a half-precision 1.7998 / -1.2998 would be, less 4.2e-6);
with 24-bit weights the products round, which is what makes a flat cell of
some levels come out 64u - 1 (36 of 255, the set closed under doubling) and
a cell near a whole number land on either side. Every cell of every
measured stack is exact (49,200 of batch one, 90,000 gradients, 255 flats),
so tvOS icons compile strictly; `--config=relax_actool_tvos_radiosity` is
accepted for compatibility and changes nothing. Xcode 27.0 on an M4 Max
and 27.1 on an M6 write the same radiosity image, and the same bytes on
every run: it is all CPU arithmetic.
Translucent visionOS layers, other brand asset roles and sizes, and layers
small enough to pack into an atlas are refused.
