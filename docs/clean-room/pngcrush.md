# pngcrush

rules_apple copies an iOS, tvOS or watchOS bundle's PNG resources with
`xcrun pngcrush -q -iphone -f 0 -rem text IN OUT` (Xcode's copypng):
Xcode's own pngcrush (1.6.4, with libpng 1.2.7 and zlib 1.2.12) writes an
Apple-optimized ("CgBI") PNG of a colour image. Off a Mac,
`tools/apple_tools/crates/pngcrush` does what it does, byte for byte. It
accepts exactly that command line. PNGs whose conversion isn't established
(below) are refused, or copied as they are with `--config=relax_pngcrush`.
Before, the ported tools carried stock pngcrush 1.8.13, which has no
`-iphone` and wrote an ordinary PNG, with its alpha dropped when the image
had none to use, and no error.

`tests/pngcrush` compares it with Xcode's pngcrush, built with Cargo's zlib
and Bazel's (1.3.2). Compared besides: 157 probes of our own of every
kind, all the same but the four refused; and, by its version for RGB and RGBA
alone, 2,068 such PNGs of a Mac's files, all the same. A script of the rule below for palette, grey and
16-bit images was also run on a Mac with Xcode 27.2, against its pngcrush, on
the 614 distinct such PNGs of its disk (up to 400,000 pixels): 605 the same,
and nine refused for a chunk they have (`vpAg`, `orNT`).

## By format

| Input | Output |
|---|---|
| 8-bit RGB, RGBA | CgBI (below) |
| 8-bit palette, grey, grey with alpha | the same format, compressed anew |
| 8-bit grey with alpha, all opaque | grey without alpha |
| any other bit depth | the file, as it is (Xcode warns of its depth) |

An interlaced image stays interlaced, Adam7's passes one after another.

## The file

- **Chunks:** a CgBI image has a `CgBI` chunk first, `0x50002006` when every pixel is opaque
  (an RGB image, or RGBA with alpha 255 throughout) and `0x50002002`
  otherwise (250 images). Then `IHDR`, with colour type 6 (RGBA) whatever
  the input's.
- **Pixels:** premultiplied BGRA, each colour `(c × a + 127) / 255` (all
  65,536 colour and alpha pairs), alpha kept. An RGB image's transparent
  colour (`tRNS`) makes its pixels four zeros, and the `CgBI` chunk still
  says opaque. Palette and grey images keep their samples. Every row is
  unfiltered (filter type 0).
- **Compression:** zlib's level 9, memLevel 9, `Z_FILTERED`, one stream: raw
  deflate (no zlib header or checksum) for CgBI, with them otherwise. That
  header gives the least window that holds the image data, as libpng writes
  it, whatever window it was compressed with.
- **Parallel decoding:** an image of 4,096 pixels or more and at least two
  rows has an `iDOT` chunk before the image data, and the stream is split in
  two, a full flush ending the first part: one `IDAT` chunk each. The first
  part takes the odd row. `iDOT` is seven big-endian 32-bit values: 2, then
  each part's first row, row count and offset from the `iDOT` chunk's start
  to its `IDAT` chunk's (40 for the first). Smaller images, and a single
  row, are one `IDAT` (14 probes around the bounds), and so are interlaced
  images.
- **Ancillary chunks,** in libpng's order: `gAMA`, `sRGB`, `iCCP`, `sBIT`,
  `cHRM`, `PLTE`, `tRNS`, `bKGD`, `oFFs`, `pHYs`, `tIME`. `eXIf`, unknown to
  that libpng but safe to copy, goes before `PLTE` if it was, else last.
  - An `sRGB` chunk brings sRGB's own `gAMA` (45455) and `cHRM` (the
    D65 white point and the Rec. 709 primaries), in place of any given.
  - An `iCCP` profile is deflated again: raw for CgBI, as the image data is.
  - A palette's `tRNS` loses its trailing opaque entries, and goes if that
    is all of them. An RGB image's goes.
  - A grey image that loses its alpha keeps `sBIT`'s first byte alone.
  - Text (`tEXt`, `zTXt`, `iTXt`), `cICP`, `hIST` and an input's `iDOT` are
    dropped: `-rem text`, chunks that libpng doesn't know and that aren't
    safe to copy, and a histogram it can't read.
  - A `tIME` after the image data stays there.
- **Refused:** chunks not named here (`sPLT`, on which Xcode's pngcrush
  crashes, `vpAg`, among others); `PLTE` in an RGBA image; a kind given
  twice; anything but text and the time after the image data; an RGB image's
  `sBIT`; and chromaticities or a profile libpng would ignore (a white point
  and primaries whose x and y exceed 1 together, a profile whose header gives
  another length).

## A device build's app icons

actool writes an icon set's 60pt@2x and 76pt@2x images into a device build's
bundle with this conversion when it is given `--compress-pngs`, as rules_apple
does, but without `-rem text`: 88 icons of Xcode 27.2's actool are its
pngcrush's output with `-q -iphone -f 0` alone. `tEXt` chunks then stay, after
`tIME` (refused beside a chunk copied after the palette), and those after the image data stay there; `iTXt` is copied where
`eXIf` is. actool uses this crate for them.
