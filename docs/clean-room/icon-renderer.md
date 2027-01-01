# Icon Composer: the derived renderer

Design for drawing an Icon Composer document's flattened images in actool
itself, so that a document no longer needs a `Flattened/` folder made on a
Mac ([actool.md, Icon Composer documents](actool.md#icon-composer-documents)).
Status: design and measured model; not yet in actool. The sidecar stays the
strict path until the renderer replaces a real document's sidecar byte for
byte on the same machine.

## The bar

Xcode draws the flattened images on the GPU (Metal, through RenderBox) in
16-bit float, then converts to 8-bit. Two Macs can differ by one 8-bit level
in a few channels, so "Xcode's output" means: the output of Xcode on a given
machine. The renderer is judged per machine against `tools/xcode_equivalence.py`:
a Nimbus macOS VM, Juicebox's container macOS forwarding Metal to that VM,
and this actool on Linux must give one IPA for the same document.

## What Xcode draws

Everything below was measured black-box on Xcode 27.2, by capturing the
Metal passes of `actool --compile` on a macOS VM (pass dumps, bound buffers
and textures) and replaying single command buffers with a cut-off draw count.
No Apple code or shader was read. The notes and scripts live outside the repo
(Logan's `applecross-restore/glass`); the numbers quoted here are from them.

For each appearance and output size, the document's one-layer glass icon is
one render pass of 18 to 22 draws over a canvas of S pixels (iOS: S = 1024,
one size per appearance; macOS: Any only, S = 28, 52, 104, 208, 412, 824 for
the 32 to 1024 outputs, each drawn anew), fed by three textures made earlier
in the same command stream:

- the layer raster (the SVG drawn at 600·(S+2)/1024 px, nearest even),
- a distance field of the layer (S+2 texels; RGBA16F at 412 and 824,
  RGB10A2 below; R = 0.5 + d/410 with d in 1024-unit canvas space, G and B
  the normal),
- the shadow mask (R8, from a blur chain).

Draws, in order (Any appearance):

1. fill: the document fill colour (the CPU stop colours of `stops.py`,
   i.e. the sRGB value Icon Composer writes with 5 decimals) dithered per
   channel with the 32×32 noise texture;
2. shadow: out = H(fill − q), q = round(1024·F(H(0.05)·H(a/255)))/1024 from
   the R8 texel; no clamp;
3. tile data for the body (reads the field);
4. body: hardware over-blend of white (or the layer colour in Dark) with
   weight k = H(krow(t)·e(d, n_y)·cov): krow a per-row half from the layer's
   vertical position t, e the edge falloff (a measured table in d and n_y,
   scale-invariant in canvas units), cov the raster alpha; blend
   out = H(H(a·(1−k)) + k);
5. glow: additive H(0.03·exp(−(d/60)²)) in half;
6. rim light and rim: additive A·ri·ro·dec·ang, with ri, ro one-pixel ramps,
   dec = 1 − f·(d_px − r0)/W, ang = clamp((n·l − cut)/(1 − cut)),
   l = (−0.7071, −0.7071); W, r0, f and A are per-size constants read from
   the draw's uniform block (W = 12 units, r0 = 6, f = 0.8, A = 0.3/0.08
   for outputs of 512 and up; W = 12 or 10 units, r0 = 0 to 3, f = 0,
   A = 0.18/0.05 below; canvases under 208 pixels since measured, see "Distances and light on macOS");
7. canvas rims: two or three rounds of (stencil, gradient, alpha effect,
   plane over): band = clamp((W_ring − sd)/W_ring) with sd the signed
   distance to the icon squircle (W_ring = 22 units, 30 for canvases of 104
   and below), u the angular coordinate clamp((cos(θ − θ_L) − cut)/(1 − cut))
   from the canvas centre (135°/0.2085 then −45°/0.4225), a corner stencil,
   colour 1.1 white dithered, opacities 0.6, 0.4 and (macOS, the white rim)
   0.08, blended premultiplied over the canvas;
8. the colour filter (two 4096-entry half tables; in-pass on macOS and
   Tintable, a separate pass on iOS Any/Dark), and on iOS a white rim after it.

Dark differs in the fill (a vertical grey gradient), the body colour (the
layer colour), the rim opacities and a hairline along the icon mask;
Tintable is black fill, white body, no canvas rims, filter in-pass.

macOS then places the canvas into the output (offset (OUT − S)/2, e.g. 824
at (100, 100) in 1024) as final = (comp·m, m + s·(1 − m)) with m the
squircle mask (AA only at the corners) and s a drop-shadow alpha; interior
pixels are the composite's, byte for byte.

## Derived or captured

The renderer computes what depends on the document and reads what does not.

Derived from the document (the formulas above): fill, shadow, body, glow,
layer rims, filter. The fill and shadow are exact at every size and
document measured; the body and layer rims are exact to half precision on
most pixels, with the open items below.

Captured per Xcode version, platform, appearance and output size, from a
Mac's render of any document (they do not depend on the document; checked
with a disc, a rounded rectangle, a triangle and a red fill, which score the
same with the disc's tables):

- the canvas-rim alphas, three rounds, one float per pixel (or the band
  field and the gradient parameters once the last rounding is known),
- the rim-band parameters W, r0, f, A_rimlight, A_rim,
- the ring band and stencil geometry (the squircle: Apple's continuous
  corner, radius ≈ 230 units; not a superellipse, not the PaintCode or
  Figma approximation),
- macOS: the squircle mask m and the drop shadow s per output size,
- the filter tables and the noise texture (already read from captures).

Provenance is part of the data: the Xcode build and the machine that drew
the captures, as the sidecar's `index.json` records them today. The tables
are small (the 1024 macOS set is a few MB as float32, far less packed) and
ship inside actool with `include_bytes!`, regenerated by a script run on a
Nimbus lease (`tools/icon_fields.py`, to write) that drives the capture and
checks each table against a fresh render before accepting it.

## Where the model stands (8-bit exact / within one level, no oracle)

| Target | Disc | Rounded rect | Triangle | Red fill |
|---|---|---|---|---|
| iOS Any 1024 | 91.2 / 98.0 | 89.2 / 97.6 | 89.9 / 97.1 | 91.0 / 97.8 |
| iOS Dark 1024 | 92.2 / 98.4 | 90.2 / 98.1 | | 92.2 / 98.3 |
| iOS Tintable 1024 | 98.9 / 99.6 | 96.9 / 98.8 | | 98.9 / 99.6 |
| macOS 1024 (with captured ring tables) | 95.1 / 99.3 | 94.0 / 98.7 | 94.3 / 98.3 | 95.4 / 99.4 |
| macOS 512 | 95.8 / 99.2 | | | |
| macOS 256 / 128 / 64 | 93.3 / 98.5, 93.3 / 97.8, 89.2 / 95.5 | | | |

The shadow ring (fill and shadow only) is 100% exact everywhere. The
macOS final placement rule reproduces the output on 99.9% of pixels.

Open rounding items, each with its structure known and its last ulp not:

1. the body weight krow: a per-row half following 1 − 0.271t² + 0.056t³
   with ±1–3 ulp jitter that is not a half-arithmetic polynomial, power law,
   texture grid or function of H(t); about 4% of disc pixels at 8 bit;
2. the canvas rims' plane-over: reads float tile values (the half attachment
   reproduces 68%); the gradient looks like a 64-stop 8-bit texture, the
   colour H(a·(1.1 + 0.0078268·(n/255 − 0.68))) with a the premultiplied
   alpha;
3. the layer's anti-aliased edge pixels (coverage below 1): k is not
   krow·cov·e(d, n_y) there;
4. the 32 px macOS size (its replay dumps need Juicebox's
   `METALHOST_DUMP_MIN=32`).

## Integration

- A new module in the actool crate beside `flattened.rs`: `glass.rs`
  (the pass model, half arithmetic via the existing f16 helpers, the fast
  reciprocal and exp2 tables already measured for the fill and filter) and
  `glass_tables.rs` (the captured constants, `include_bytes!`, with a
  manifest naming the Xcode build and machine).
- Strict mode is unchanged: a document compiles with a current `Flattened/`
  folder. When the folder is absent, strict actool renders with the derived
  renderer only if its self-check passes for that document's class
  (appearance, platform, sizes all covered by exact-rated stages), otherwise
  it refuses as today. `--config=relax_actool_icon_composer` keeps accepting
  the renderer's output regardless.
- Landing rule (agreed 11-28): the renderer lands only when, for a real
  document (Visor's), its output equals the document's sidecar byte for byte
  on the machine that made the sidecar. Until then it ships dark, exercised
  by tests against the captured pass dumps.
- `tools/xcode_equivalence.py` already allows the flattened pixels for a
  document; a `--icon-pixels=exact` switch makes it compare them, for the
  per-machine runs.

## Verification

- Stage tests: for each captured document and size, the derived stages are
  compared with the replay dumps after each draw (fill+shadow, body, glow,
  rims, canvas rims, filter), reporting exact-half and 8-bit histograms, as
  `glassmodel_s.py` does now. These run off a Mac from stored dumps.
- Table tests: each captured table is checked against a second capture
  from another document (document independence) and the same document on a
  second run (determinism).
- Equivalence: the three-way run (VM, container macOS, Linux) on Visor's
  document through `xcode_equivalence.py`.

## Plan

1. Port the Any pipeline for iOS 1024 and the macOS sizes into `glass.rs`
   with the current tables; wire the stage tests on the stored dumps.
2. Capture session: 32 px dumps, the float tile attachments for the canvas
   rims at every size, Dark and Tintable for macOS if Xcode ever writes them,
   and the per-size tables for Xcode 27.2 into `glass_tables.rs`.
3. Close items 1–3 above or accept them as captured per-size data where
   they are document-independent (none of them is entirely).
4. Dark and Tintable, multi-layer documents and the other layer effects
   (blur, specular, translucency) follow the same split; each is measured
   before it is written.

## Landing status (2026-12-07, morning)

The landing rule asks for a real document's sidecar byte for byte. Nothing
reaches it yet; this is what does and does not. Logan's decision of
2026-12-06: the renderer ships behind `--config=relax_actool_icon_composer`
as a within-one-level mode (then iOS documents of one group of SVG layers
over a solid fill; strict mode keeps the sidecar and the default does not change),
while the byte-exact items below stay open.

### Byte-exact today, per stage

- The fill and its dither, the drop shadow's blend, the colour filter and
  the output chain (RGBA16F → Display P3 16-bit PNG → sRGB 8-bit) were
  byte-exact for the solid-fill document on 11-27 (0 of 3,145,728 bytes).
- The canvas rims: the three rounds' source fields are captured constants,
  byte-identical across documents (Visor's three fields equal the disc's),
  for iOS at 1024 and for macOS at every texture size, with the rounds'
  weights fitted exactly on the replay pairs (every changed pixel) for the
  first two rounds at every size and the third at 64.
- The hairline over a dark fill (Any) is a captured white field blended at
  weight 1: every straight-edge pixel exact, 201 corner pixels of 329k one
  half ulp off.
- The layer raster for SVG paths: the one-partial-pixel rule, 384,322 of
  384,384 pixels of Visor's union raster exact in alpha, the other 62 one
  half ulp (the f32 order of the area formula). The triangle probe exact.
- The body weight in the interior: 93% of rows exact, the rest one half
  ulp; the GPU probe showed the arithmetic is reproduced bit for bit, so an
  input is missing. Inside anti-aliased pixels exact.
- The glow's anti-aliasing: the factor clamp(0.5 + 1.2 d / fwidth(d)) on the
  field's own distance, fwidth over the 2x2 pixel quad and capped at 85
  next to Xcode's zero texels; every pixel of three documents' replays
  within one ulp, 99.9% of the disc's and rectangle's ramp pixels and all
  of Visor's hard-edge pixels exact.

### Composite scores (every 4th pixel, exact in half / within one 8-bit level)

| Document, appearance, size | exact half | within one level |
|---|---|---|
| disc, iOS Any 1024 (of 65,536) | 65,153 (99.4%) | 65,513 (99.96%) |
| disc, iOS Dark 1024 | 62,778 (95.8%) | 65,536 (100%) |
| disc, iOS Tintable 1024 | 65,168 (99.4%) | 65,497 (99.9%) |
| Visor, iOS Any 1024, captured inputs | 64,854 (99.0%) | 65,485 (99.9%) |
| Visor, iOS Any 1024, everything derived | 63,440 (96.8%) | 65,098 (99.3%) |
| disc, macOS 1024 (of 42,436) | 41,995 (99.0%) | 42,408 (99.9%) |
| disc, macOS 512 | 41,935 (98.8%) | 42,229 (99.5%) |
| disc, macOS 256 (of 43,264) | 42,560 (98.4%) | 43,024 (99.4%) |
| disc, macOS 128 (of 10,816) | 10,515 (97.2%) | 10,628 (98.3%) |
| disc, macOS 64 (of 2,704) | 2,596 (96.0%) | 2,626 (97.1%) |

A half-ulp error flips the 8-bit output level about one time in eight, so
the half column bounds the byte-exact fraction and the within-one column
bounds a tolerance mode.

### What is missing, by pixel class

1. Body rows (about 1% of the canvas, one half ulp): 7% of the interior
   rows take a weight one ulp off. The row parameter is now known to come
   from the layer quad's UV mapping (the body draw's uniforms carry 512 over
   the layer's height and the UV centre; eight probe documents), but no
   closed form of it fits more than 87.6% of rows, and scaled layers only
   84–89%. (Since established: the layer's bounds are not whole pixels; see
   the last section.)
2. The edge zone (within 25.8 units of the boundary, about 2% of the
   canvas): the edge factor read in half from the field value gives 77% of
   those pixels exact at the 410 scale (409.6, the rims' scale, is worse).
3. The rim band's last ulps: after its 409.6 distance scale and its
   anti-aliased edges, 92% of the band's replay pixels are exact; what is
   left is sub-percent in the amplitude and decay with no clean structure.
4. The glow's last four field levels of 917, and Dark's background ramp on
   58 of 686 pinned rows (its start 102.4 over 819.3 fits the rest; the
   band is eight tenths since, see `band` in glass.rs).
5. Derived inputs: the jump flood's seeds are now pinned for partial pixels
   (direction the Sobel gradient of the alphas, length the straight-edge
   area inversion at that angle, capped at 15/32), but the field built from
   them is only 78% exact near the edge against 75% for exact geometry, so
   the flood's own choices are not yet reproduced; the shadow within one
   level on 92.5% of its pixels (since established: see the last section). Together they cost Visor about 1,000 exact pixels of 65,536.
6. Analytic primitives (`<circle>`, `<ellipse>`, `<rect>`): Xcode draws them
   with a smoothstep of distance over fwidth plus a GPU vertex-snapping
   shift; 28% exact. Curve flattening of paths is unmeasured.
7. Scaled layers: their raster is one pixel larger than the geometry about a
   centre half a pixel up and left (measured with content edges on whole
   pixels only); the small macOS sizes read a 10-bit field.

### A tolerance mode

The within-one-level mode ships behind the relaxed flag (Logan's decision of
2026-12-06). Any documents with path layers at 1024 are within one level on
99.9% of pixels from captured inputs (Dark on every sampled pixel) and on
99.3% everything derived. Byte-exactness additionally needs items 1, 2 and 5
above, and the band's and glow's last ulps.

The chain after the GPU ships too (Logan's decision of 2026-12-06, like the
rim source fields): the measured vImage linearisation tables and encode
thresholds for both 16-bit conversions, the exact f32 matrices, ImageIO's
rounding and the 127 x 127 ordered dither tile, LZFSE-compressed in
`data/glass` (650 KB). From Visor's captured composite it gives Xcode's own
8-bit image with 0 of 1,048,576 pixels differing; the relaxed rendering of
Visor's document from its SVGs alone is byte-exact against that image on
97.7% of pixels.

## Automatic gradients

How Xcode 27.2 turns an `automatic-gradient` fill into two stops, read
black-box from the fill draw's uniforms (an interposer of our own on public
API, recording the fragment buffer of the background draw for our own
one-colour documents) over 426 colours: greys every 0.01, ramps of each
primary and secondary, and Logan's icon colours. No shader code was read;
only the parameters the draw receives and the images it produces.

- The colour goes to Display P3 as a solid fill's does (the f32 matrix and
  the ICC curve, see `glass::stop`), giving P (encoded).
- Y' = 0.2126 P.r + 0.7152 P.g + 0.0722 P.b (Rec. 709 weights on the
  encoded components; P3's own luminance row and Rec. 601 both misclassify
  colours near the steps). S = Y' + 1.2 (P - Y'): the chroma raised by 1.2.
- Y' <= 0.75: the top stop is S mixed toward white by t, clamped to [0, 1]:
  t = 0.2 for Y' <= 0.25, 0.25 for Y' <= 0.5, 0.3 above. The bottom stop is
  the colour itself.
- Y' > 0.75 (a light colour): the top stop is the colour itself and the
  bottom one 0.9 S, clamped.
- Each stop then goes through the solid fill's chain (B lookup, P3 to sRGB
  matrix, A lookup) to the half values the draw reads.

Every stop of 421 of the 426 colours comes out bit for bit. The five others
differ in one channel by one table step, at a lookup index boundary or a
component near zero, the same class as the solid chain's. (It was 418 until the
curves took the profile's own numbers: see
[The last level](#the-last-level-2026-12-25).)

The gradient is vertical over the band Dark's system gradient uses (102.4
to 921.6 of 1024 units). With u the position in the band, t = 1.4287 u
for a dark colour (top stop at the top, bottom stop from 70% down) and
1.4287 u - 0.4285 for a light one (top stop down to 30%, the bottom stop
at the bottom). The uniforms carry a second segment (3.334 u - 2.334, or
infinite slopes for a light colour) that only repeats the end stop. u
rounded to half and the mix B t + H(A H(1 - t)) fit a captured fill pass
best (Printer's colour, before dithering to 8 bits: 90.1% of 16-bit values
exact, 98.8% of the 8-bit image outside the glyph); the band and the mix are
since exact, see [Half precision](#half-precision-shadow-tiles-and-layer-fills-2026-12-23).
Dark ignores the colour
and draws the system-dark gradient (captured); what a light layer takes from
the fill there is under [Groups](#groups-dark-and-tintable-2026-12-22).

Corpus effect (Logan's documents, iOS, every 7th pixel): Printer's Any
appearance goes from the flat fallback to 90.2% exact, 98.6% within one
level, its glyph being most of what is left (its tintable appearance, with
no gradient, scores 94.0%).

## Glass-off layers

A layer with `"glass": false` is drawn flat inside its group: no body, no
glow, no layer rims. Read black-box from captures of Logan's own Storybook
and Playground documents (an interposer of our own recording pipeline
names, parameters and render targets; no shader code read) and from
Xcode's flattened images of variants of Logan's documents.

- The layer pass is unchanged: every layer of the group goes into one
  RGBA16F raster at the union's bounds (`pass001`; Storybook's 776x552 at
  124, 239, one empty row more than the bounds give). Linear gradients in
  that pass interpolate the stops' encoded sRGB components and are dithered
  there with the fill's 32x32 noise texture, at raster texel coordinates
  (offset 0, channels r = i+2, g = i+1, b = i).
- The composite draws, in order: the fill, the plane, the shadow, then the
  layer raster as an image, premultiplied source-over, then the canvas rims
  and the filter. There are no body, glow or layer-rim draws.
- The model holds one answer per group: every layer glass or every layer
  flat. Mixed groups keep the flat renderer.

Two smaller rules came out of the same work:

- The SVG reader now takes strokes (filled as tiny-skia's outline) and a
  fill's or stroke's opacity (scaling coverage, measured on flat layers
  only), and draws a group's layers the last listed first, as the stack
  does. Storybook's union raster: alpha exact on 99.6% of its non-zero
  pixels, every channel within 1/512 on 98.7%. The misses are the
  gradients' pre-dither values, a half ulp off (not established).
- The hairline Any draws over a dark fill belongs to solid fills only. An
  automatic gradient draws none: Storybook's edges are exact without it,
  and Visor's document with its fill made automatic scores 97.1% exact
  without against 96.1% with. Visor with its layers set to glass off, and
  with translucency disabled, keeps it.

Visor's document with every layer set to glass off: 99.5% exact, 100%
within one level (iOS Any, every 7th pixel). Storybook's Any appearance
moves from the flat fallback (7.8% exact, 35.4% within one) to 86.0% exact,
99.0% within one. Playground still falls back (a clip path and radial
gradients).

## Groups, Dark and Tintable (2026-12-22)

Read black-box from Xcode's flattened images of Logan's documents, of
variants of them and of small probe documents of our own (colour swatches,
opacities, two overlapping layers). No captures of the passes were needed
and no shader code was read; each rule is the one that fits the images.

**Groups.** Groups composite one over another, the last listed first. Each
draws its shadow, body, glow and layer rims; the canvas rims and the filter
are drawn once, at the end.

**Several glass layers in a group** (individual lighting). The group has one
body, drawn from the raster of all its layers, and one distance field, which
holds at each texel the distance of the topmost layer covering it (its exact
reach: see the last section). The rims,
glow and body edge all read that field; where it jumps from one layer to
another, the jump widens the rims' anti-aliasing. Drawing a body per layer
draws the lower layers twice and does not fit.

**A layer's field shape** is the outline of the union of every path it
fills, `fill="none"` included, and of its strokes with the dashes cut. The
shadow mask weighs each layer by its fill opacity. In the raster, a hole's
edge coverage is subtracted.

**Disabled translucency** draws the body opaque: its weight is the coverage.
This replaces the earlier reading that a disabled group draws as 0.3 (Visor
with translucency disabled, Any: 79.3% to 99.0% exact).

**Dark, a light layer taking the fill.** The layer's shapes become opaque.
An automatic gradient runs over the layer's own rows, not the canvas's, with
the two stops Any's background uses and a smoothstep of s, where u is the
position in the layer and s = u / 0.7, or (u - 0.3) / 0.7 for a light colour,
clamped to [0, 1].

**Scaled artwork's dither** starts one texel earlier on each axis (noise
offset 31, 31). Printer's Dark: 68.5% to 90.6% exact.

**Tintable greys.** A solid colour becomes the Rec. 709 luma of its filtered
value, rounded to a whole 255th: 25 of 26 unambiguous swatches, with
(254, 218, 160) one level off. A gradient's stop becomes its linear-light
luminance, encoded back to sRGB; Storybook's cover is within 0.3 of a level.
(Since replaced by one pass over the raster: see the last section.)

Corpus effect (Logan's documents, iOS, every 7th pixel, exact / within one
level, percent). Main drew those marked * with the flat fallback, at 0 to 8%
exact in Any and Dark and 48 to 60% in Tintable:

| Document | Any | Dark | Tintable |
|---|---|---|---|
| Applications * | 94.9 / 99.0 | 95.2 / 99.0 | 87.2 / 98.0 |
| Issues * | 95.3 / 99.1 | 95.6 / 99.2 | 94.9 / 99.1 |
| Monitor * | 97.0 / 99.4 | 95.4 / 99.4 | 82.8 / 97.5 |
| Shireworks * | 94.9 / 98.6 | 95.1 / 98.6 | 97.3 / 98.8 |
| AgentUI * | 97.2 / 99.4 | 95.8 / 99.3 | 95.4 / 99.2 |
| Printer (Dark *) | 90.6 / 98.7 | 90.6 / 99.1 | 94.0 / 98.8 |
| Storybook (Dark, Tintable *) | 86.6 / 99.1 | 91.9 / 99.1 | 72.2 / 87.5 |
| Visor | 97.7 / 99.4 | 96.9 / 99.4 | 98.6 / 99.6 |

Visor's Tintable was 78.8 / 79.0 before the grey rule. No image of the
corpus scores lower than before.

Not established:

- Tintable greys of gradients near white: Storybook's pages stay about one
  level off, and account for most of its misses (its 72.2 / 87.5 above is
  77.0 / 92.9 with the next section's gradient rules).
- Applications' and Monitor's Tintable: both scored slightly higher (91.9
  and 83.3% exact) before solid greys were rounded to 255ths, though the
  swatches need the rounding.
- The rims at sharp corners, where Xcode's normals are smoother than ours,
  and the anti-aliasing of analytic circles.
- Curve flattening: 64 segments a curve instead of 16 helps some documents
  and hurts others. (Since established, like the analytic circles: see the
  last section.)

## Layer shadows, layer fills, lighting (2026-12-22)

Read the same way, from Xcode's flattened images of 27 probe documents of our
own (one feature each, and swatches of 49 colours) and of Logan's documents.

**Layer-colour shadow.** The neutral shadow's downsample and blur, run on the
layers' own premultiplied colours, then subtracted: c - 0.5 o (a - rgb), o the
shadow's opacity. A neutral shadow is the same with black at 0.1 o. White
casts none. The strength is linear in o (0.2, 0.5 and 1) and the colour is the
sRGB one. Tintable draws it as a neutral shadow. (The order of the steps is
since established: see the last section.)

**Combined lighting** lights a group's layers as one shape: one distance field
of their union. With one layer the image is the individual one's, every pixel.

**No specular**: the layers have no rims; the rest is unchanged.

**A layer's own fill** colours its shapes, opaque whatever the SVG's opacity:
a solid one as the icon's background is coloured, an automatic gradient eased
over the layer's rows (above). In Dark a layer without a fill for dark goes
by its fill, not its image, when deciding whether it is light and takes the
icon's.

**SVG gradient stops** are clipped to the gamut of the Generic RGB colour
space: pure red is drawn as 255, 38, 0 and blue as 4, 51, 255. The published
profile's colorants give all 49 swatches within 0.7 of a level; plain SVG
colours are not clipped.

**Tintable greys.** A layer's fill takes the Rec. 709 luma of its Display P3
components, where an SVG's colour takes its sRGB ones; a solid one is rounded
to a whole 255th, an automatic gradient's stops are not (both read more
closely since: "Icons of random colours and shapes"). Gradients are
dithered per channel as elsewhere and the luma of the result is drawn, so the
three channels are equal.

Corpus effect (iOS, every 7th pixel, exact / within one level, percent), all
drawn flat before:

| Document | Any | Dark | Tintable |
|---|---|---|---|
| Overcast | 94.3 / 99.3 | 91.8 / 99.1 | 97.8 / 99.4 |
| GitHubDrive | 92.8 / 99.0 | 93.1 / 99.5 | 98.7 / 99.6 |
| Images | 93.2 / 99.1 | 90.9 / 99.0 | 84.2 / 98.3 |
| USBImageImporter | 91.1 / 98.6 | 90.0 / 98.7 | 85.4 / 98.5 |

Not established: the last 2% of the layer-colour shadow's strength (its
opaque probes score 88 to 97% exact in Any against a neutral one's 98.8%), a
translucent layer's (85%), and Tintable greys that stay one level off
(Applications' blues, near-white gradient stops).

## Clip paths and radial gradients (2026-12-22)

Fitted to Xcode's flattened images of Logan's Playground document (three
glass-off layers).

- A clip path's coverage multiplies the path's, and the layer's bounds are the
  clipped ones. Clips of one plain path only; a clip on a glass layer was drawn
  flat until [2026-12-31](#blend-modes-png-layers-blurred-groups-and-clip-paths-2026-12-31).
- A radial gradient (its focus at its centre) runs over the distance from its
  centre, in the gradient's own space.
- Stops of different opacity interpolate premultiplied (93.6% exact against
  92.1% for plain components). The dither is added to the plain colour, before
  coverage and opacity; added to the premultiplied one it scores 89.5%.

Playground, drawn flat before (3.0% exact in Any and Dark, 54.2% in Tintable):
93.6 / 99.6 in Any, 93.5 / 99.6 in Dark, 92.0 / 99.1 in Tintable. All 18 of
Logan's documents now go through the composite in every appearance.

## Tintable's grey pass, curves and analytic shapes (2026-12-23)

Read from Xcode's flattened images of Logan's documents and of our own
swatches (49 solid colours and 49 constant gradients in Tintable, and a
gradient from black to white).

**Tintable's greys.** The greys are made by one pass over a layer's raster,
not colour by colour as described above. Each premultiplied texel, a
gradient's dither already in it, is

1. rounded to 8 bits a channel;
2. taken to encoded Display P3 and back through the filter's tables, and
   rounded again;
3. replaced by the Rec. 709 luma of that, rounded to a whole 255th.

What shows it: in a dark swatch the output follows the green noise alone, with
a weight of one, because one level of green moves the luma by 0.72 and one of
red or blue by too little to change the rounded grey. All 27 solid colours
measured, among them the two the earlier rule missed, and 234 of the 238 greys
of the black to white gradient come out at Xcode's level. A gradient's stops
and a layer's own fill are made grey before the pass, by their own rules above.

**Curves** are flattened into n segments of equal parameter: ceil(sqrt(3 m))
for a cubic, ceil(sqrt(2 m)) for a quadratic, where m = |(X, Y)| and X and Y
are the largest second differences of the control points on each axis (Wang's
bound with a tolerance of a quarter of a pixel). One n brings each large curve
of Playground and Storybook from thousands of levels of error along it to
about one a pixel, and the rule gives it for all of them. It depends on the
curve's direction: a 60 degree arc takes 7 segments lying flat and 8 at 60
degrees, a card's corner 11 turned by 12 degrees and 12 by 4. The layer's
bounds are the curve's own. The quadratic's constant rests on two corners.

**Analytic shapes.** `<circle>`, `<ellipse>`, `<rect>` with its axes along the
canvas's, and the stroke of one straight segment with round ends are drawn as
distances: coverage is smoothstep(d / fwidth(d) + 0.5), the derivatives taken
over the 2x2 texels of a quad counted from the raster's corner. A rectangle
turned off the axes is an ordinary path. (A stroke of several segments is
drawn by distance too: see the last section.)

Corpus effect (iOS, every pixel, percent within one level, and the pixels more
than 16 levels off), before and after:

| Document | Any | Dark | Tintable |
|---|---|---|---|
| AgentUI | 99.35, 317 / 99.51, 142 | 99.33, 424 / 99.48, 170 | 99.17, 406 / 99.57, 140 |
| Applications | 98.94, 725 / 99.36, 414 | 98.97, 1009 / 99.40, 426 | 97.98, 822 / 99.11, 405 |
| GitHubDrive | 98.98, 85 / 99.18, 78 | 99.45, 325 / 99.66, 182 | 99.56, 92 / 99.75, 79 |
| Images | 99.07, 305 / 99.26, 251 | 99.05, 740 / 99.22, 227 | 98.27, 556 / 97.83, 220 |
| Issues | 99.11, 993 / 99.33, 587 | 99.24, 836 / 99.46, 462 | 99.07, 527 / 99.30, 415 |
| Monitor | 99.40, 294 / 99.64, 112 | 99.41, 393 / 99.67, 139 | 97.47, 388 / 99.41, 112 |
| Overcast | 99.26, 294 / 99.47, 14 | 99.15, 662 / 99.57, 107 | 99.41, 911 / 99.67, 59 |
| Playground | 99.56, 529 / 99.66, 0 | 99.56, 552 / 99.67, 0 | 99.09, 348 / 99.52, 0 |
| Printer | 98.67, 714 / 98.91, 58 | 99.07, 208 / 99.32, 85 | 98.75, 803 / 98.98, 64 |
| Shireworks | 98.57, 951 / 98.89, 478 | 98.57, 961 / 98.89, 480 | 98.79, 757 / 99.07, 395 |
| Storybook | 99.05, 379 / 99.46, 0 | 99.05, 529 / 99.46, 0 | 92.94, 261 / 99.30, 0 |
| USBImageImporter | 98.55, 323 / 98.92, 225 | 98.71, 788 / 99.03, 217 | 98.45, 420 / 98.66, 211 |
| Visor | 99.42, 113 / 99.42, 113 | 99.43, 114 / 99.43, 114 | 99.59, 107 / 99.59, 107 |

Storybook, flat throughout, is within two levels of Xcode at every pixel in Any
and Dark (87.0 and 92.4% exact). Images' Tintable has fewer pixels within one
level than before, though more exact (86.6% against 84.3%) and fewer far off:
it stays about a third of a level dark, which its rounding no longer hides.

Not established:

- the rims along slanted edges and at corners, which follow the distance field
  (since established for the most part: see the next section);
- translucent shapes over one another in Tintable, up to a level off
  (Applications' cards), and Images' third of a level;
- dashed and curved strokes, and those of several segments (Issues, GitHubDrive,
  Applications), drawn as tiny-skia's outlines.

## Glass edges (2026-12-23)

Fitted to Xcode's flattened images of six of Logan's glass documents (AgentUI,
Applications, Issues, Monitor, Shireworks, Visor), then checked on all 18.
The jump flood's form (steps 128 to 1 on this canvas, seeds along the Sobel gradient of the
alphas, coverage kept between 1/32 and 31/32) was measured earlier on our own
disc and squares.

**Normals** are the central gradient of the distance blurred by a Gaussian
of 4.5 texels (a fit; since measured: see the last section). All six documents score best there (4, 4.25, 4.75 and 5 were
tried), and boxes, repeated boxes and spread 1-2-1 passes of the same width do
no better. This is what rounds the rims at corners: Shireworks goes from
11,668 pixels more than one level off to 3,386.

**Distances inside** are the flood's from the coverage's own seeds. A full or
empty texel has a seed only where the alpha steps by more than 31/32 along one
axis (since replaced by the gradient's size: see "Whole texels' seeds"). Outside, the exact distance
scored better (since explained: see the last section). (The seeds' lengths and the field's scale are in the last
section.)

**A group's field** starts as the lowest layer's own, everywhere. Each other
layer's replaces it where that is less than a pixel outside the layer's shape
(just at that limit a macOS icon has a mixture of the two, see "Distances and light on macOS").
So one pixel past an upper layer's edge the field falls back to the lower
layer's, the step widens the glow's anti-aliasing, and a faint light shows
outside the edge: Visor's bar and jaw and AgentUI's front card have it, the
lowest layer of each does not.

**The body outside its edge** turns opaque again over one pixel: its weight is
k + (1 - k) |d|. This replaces a fitted factor of the coverage that depended on
the normal; the factor's values on a disc, 1.17, 1.31 and 1.51 at the top, the
middle and the bottom, are 1/k at those rows. On dark dots over a white card the
old factor was up to 12 levels off, and this is exact on nearly every pixel.

Corpus effect (iOS, every pixel, percent within one level, and the pixels more
than two levels off), before and after:

| Document | Any | Dark | Tintable |
|---|---|---|---|
| AgentUI | 99.51, 2597 / 99.81, 448 | 99.48, 2788 / 99.85, 531 | 99.57, 1889 / 99.83, 471 |
| Applications | 99.36, 2546 / 99.61, 1062 | 99.40, 2662 / 99.68, 1131 | 99.11, 2477 / 99.34, 1109 |
| GitHubDrive | 99.18, 1687 / 99.32, 919 | 99.66, 1825 / 99.80, 1001 | 99.75, 1571 / 99.86, 880 |
| Images | 99.26, 2751 / 99.69, 258 | 99.22, 2850 / 99.68, 305 | 97.83, 4105 / 98.24, 1403 |
| Issues | 99.33, 2613 / 99.56, 1226 | 99.46, 2340 / 99.69, 906 | 99.30, 2274 / 99.52, 826 |
| Monitor | 99.64, 1602 / 99.81, 311 | 99.67, 1777 / 99.87, 365 | 99.41, 1717 / 99.59, 404 |
| Overcast | 99.47, 883 / 99.60, 216 | 99.56, 1630 / 99.80, 454 | 99.67, 1228 / 99.85, 363 |
| Printer | 98.91, 1908 / 99.29, 369 | 99.32, 2032 / 99.75, 653 | 98.98, 2026 / 99.39, 394 |
| Shireworks | 98.89, 6035 / 99.72, 857 | 98.89, 6009 / 99.72, 868 | 99.07, 5063 / 99.76, 720 |
| USBImageImporter | 98.92, 3037 / 99.43, 495 | 99.03, 3208 / 99.56, 501 | 98.66, 3038 / 99.15, 547 |
| Visor | 99.42, 3938 / 99.83, 321 | 99.42, 3927 / 99.83, 318 | 99.59, 2299 / 99.88, 258 |

Storybook and Playground have no glass and are unchanged. No document scores
lower in any appearance.

Not established:

- single pixels, up to 30 levels, where the rim starts on circles and rounded
  ends: the field's step there is a fifth of a pixel, so a seed a few
  hundredths off moves it;
- empty pixels beside an edge at exactly 45 degrees, which Xcode leaves dark
  where ours has the faint light (62 pixels of Visor's, 4 levels);
- the strokes and Tintable leftovers of the section above.

## Half precision, shadow tiles and layer fills (2026-12-23)

Read from Xcode's flattened images of Logan's documents and of about 40 probe
documents of our own (rectangles, bars and thin marks with whole and
fractional edges, one shadow or body each). The shadow's scale, offset and
blur taps are the parameters of the recorded draws.

**Why a rounding error can be two levels.** Any's colour filter reads its
tables by a half whose low three bits are dropped, twice over. Above half
brightness one step of a table is a whole level, so an error of one unit in
the last place before the filter can come out as two levels. An image within
one level everywhere needs values before the filter right to the last bit.

**mix(a, b, t)** in half is H(H(a - a t) + b t), two fused steps. With it, the
band's height and the gradient's two constants as halves
(1.4287109375 and 0.428466796875), Any's automatic gradient beside the glyph
is exact at every pixel of 11 of 12 documents (columns 26 to 58, rows 300 to
720). The twelfth, Storybook, is 95.9% exact: one channel of one stop is a
table step low (since right: see [The last level](#the-last-level-2026-12-25)). Dark's system gradient and SVG gradients take the same mix.

**SVG gradient stops** are kept in exact linear light, rounded to half and
encoded by the filter's own table.

**The body** is blended as H(H(k H(colour)) + H(c H(1 - k))). Its weight runs
over the layer's own bounds, not those rounded to whole pixels: with
Printer's 128 to 896 (it was read as 127 to 896, a scaled layer's raster being
one pixel larger) all 516 rows whose weight the image pins are exact, against
313.

**Shapes over one another** in a layer's raster are blended as
H(src + dst H(1 - a)), a = H(H(coverage) H(opacity)). Only one shape over
another shows it: the bars on the cards of Applications (body pixels not exact:
8.5% to 1.6%) and Issues (15.0% to 2.1%).

**A layer's own gradient fill** is a rectangle over the layer's bounds, an
analytic shape as below, masked by the layer's shapes. A side of a shape that
lies on the bounds is so anti-aliased twice: a covered quarter leaves 0.04 of
the fill, three quarters 0.63. USBImageImporter's and Images' shadows show it
along their straight sides alone (pixels not exact: 7.5% to 1.4%). A layer that is one
plain rectangle is not masked so, and several shapes are merged first
([Rectangles, boxes and shadows' paints](#rectangles-boxes-and-shadows-paints-2026-12-26)).

**Rectangles.** One with its axes along the canvas's, a `<rect>` or a plain
path of four sides, is an analytic shape when its thinner side is at least 2.5
drawn pixels, and otherwise a path, by area (measured: 2.34 is by area, 2.58 is
not). The same holds in the shadow's tile, at the tile's size.

**Shadows** are not made from the raster. Each layer is drawn again, by the
same rules (curves flattened for the size, rectangles analytic or not), into an
8-bit tile at 15/64 of the canvas's scale on a grid of its own, a canvas point
X lying at (X + 16) 15/64. The tile is blurred across, then down, stored in 8
bits after each, by six bilinear taps a side: a Gaussian of 5.25 texels, two
texels a tap, the first tap taken on both sides of the texel itself (offset
0.6626). It is read back at (x + 0.5) 15/64, through a quadratic B-spline (see
the last section).

- A neutral shadow subtracts q = round(1024 H(0.1 o) H(a)) / 1024. No other
  step size, nor none, fits.
- A layer-colour one subtracts q = round(1024 H(0.5 o) H(a)) / 1024, then adds
  its colour, in a second step (as corrected in the last section). White's
  shadow is not quite nothing for that: Overcast's cloud, 14.1% of the shadow's
  pixels not exact before, 3.2% after.

The lowest group's neutral shadow is now 98.4% exact or better in every
document, and 99.7% or better in the probes.

Corpus effect (iOS, every pixel, percent exact and within one level), before
and after:

| Document | Any | Dark | Tintable |
|---|---|---|---|
| AgentUI | 97.9, 99.81 / 99.2, 99.88 | 96.8, 99.85 / 97.6, 99.83 | 98.7, 99.83 / 98.8, 99.83 |
| Applications | 96.1, 99.61 / 98.7, 99.77 | 96.4, 99.68 / 98.0, 99.76 | 96.2, 99.34 / 96.4, 99.36 |
| GitHubDrive | 93.4, 99.32 / 96.3, 99.61 | 93.7, 99.80 / 95.5, 99.80 | 99.2, 99.86 / 99.2, 99.86 |
| Images | 94.3, 99.69 / 98.2, 99.86 | 92.0, 99.68 / 97.1, 99.85 | 87.0, 98.24 / 89.0, 98.68 |
| Issues | 96.0, 99.56 / 98.3, 99.70 | 96.2, 99.69 / 97.8, 99.74 | 97.2, 99.52 / 97.4, 99.53 |
| Monitor | 97.5, 99.81 / 98.9, 99.88 | 96.1, 99.87 / 97.5, 99.87 | 96.7, 99.59 / 96.7, 99.59 |
| Overcast | 95.0, 99.60 / 98.5, 99.87 | 93.1, 99.80 / 95.1, 99.79 | 98.7, 99.85 / 98.8, 99.85 |
| Playground | 93.7, 99.66 / 98.1, 99.88 | 93.7, 99.67 / 97.7, 99.88 | 95.8, 99.52 / 96.3, 99.59 |
| Printer | 91.7, 99.29 / 97.4, 99.70 | 92.0, 99.75 / 95.9, 99.83 | 95.0, 99.39 / 97.8, 99.74 |
| Shireworks | 96.7, 99.72 / 98.4, 99.72 | 96.9, 99.72 / 97.9, 99.72 | 98.7, 99.76 / 98.8, 99.77 |
| Storybook | 87.0, 99.46 / 93.1, 99.95 | 92.4, 99.46 / 98.6, 99.95 | 94.0, 99.30 / 94.8, 99.40 |
| USBImageImporter | 92.7, 99.43 / 97.4, 99.71 | 91.5, 99.56 / 96.4, 99.76 | 90.0, 99.15 / 91.8, 99.22 |
| Visor | 98.1, 99.83 / 98.5, 99.83 | 97.3, 99.83 / 98.3, 99.83 | 98.9, 99.88 / 99.0, 99.88 |

The pixels more than one level off fall in all but four places: AgentUI's Dark
goes from 1578 to 1838, Overcast's from 2080 to 2163, and Monitor's Tintable
from 4306 to 4342; GitHubDrive's Tintable stays at 1446.

Not established:

- Storybook's red stop, one table step low;
- the strokes, as in the sections above;
- a coloured layer's shadow, the body near its edge and the rims: see the next
  section.

## The distance field's seeds, and the body and rims on it (2026-12-23)

Read from the seed vectors of our own probe documents recorded on 2026-12-07
(squares along the axes and turned by 2 to 60 degrees; 10,836 seeds away from
corners) and from Xcode's flattened images.

**The seed's length is read from a table.** At one angle the captured length
is that of a straight edge leaving the texel's alpha exactly where the alpha is
an odd multiple of 1/32, and a little longer between, as a straight line lies
above a convex curve. So the length comes from a table 16 texels wide in alpha,
read bilinearly. Trying axes and sizes for the other coordinate, 16 texels over
the smaller component of the Sobel gradient over the larger fits best: the
median error is 0.00004 of a pixel, where the edge's own length was 0.0012 off
near the corners of a texel. The outer texels' centres explain what were
separate rules: an alpha is held between 1/32 and 31/32, and a side along an
axis seeds one half ulp short of 0.5 - a, being read at a slope of 1/32, whose
cosine is 0.9995.

**The flood's vectors are halves** at every step.

**The field is in units of 409.6** (0.4 of the canvas), and the body, the
glow and the rims all read it so. The 410 used before for the first two, and to
encode the field, stood in for the seeds' error. The glow's Gaussian is then
59.935 units wide (59.93 to 59.95 fit alike).

With that, the single pixels up to 30 levels off where a rim starts are gone:
at that depth a step of the field is a fifth of the rim's ramp, and a seed a
hundredth of a pixel long moved it.

**The rims' decay** starts where the band does: 1 - 0.8 clamp((d - start) /
width), in half. The anti-aliased foot before the start was drawn brighter.

**The body's weight** is k = smoothstep(y) as H(H(y y) H(3 - 2y)), with

    y = H(inside + clamp(1 - d H(1/25.8)) H(rim - inside))
    inside = mix(1, H(1 - v), t)
    rim = mix(H(1 - 0.8 v), H(0.61), t)

for a translucency v, a depth d and a row t down the layer. Of the interior
rows whose weight the images pin, every one is exact in six documents
(Printer 559, Shireworks 348, AgentUI, Applications, Issues, Overcast), Visor
has 367 of 368, GitHubDrive 449 of 456, USBImageImporter 437 of 453 and Images
470 of 511.

**A layer-colour shadow's tile** holds 8-bit premultiplied Display P3, turned
back to sRGB as it is read. Seen in probes of one shape in 16 colours: greys
were 99% exact without it, purple 96.5% and red 94.7%; now 98.7% and 98.5%.

Corpus effect (iOS, every pixel, percent exact and within one level), before
and after:

| Document | Any | Dark | Tintable |
|---|---|---|---|
| AgentUI | 99.2, 99.88 / 99.7, 99.95 | 97.6, 99.83 / 98.2, 99.91 | 98.8, 99.83 / 99.5, 99.94 |
| Applications | 98.7, 99.77 / 99.3, 99.88 | 98.0, 99.76 / 98.6, 99.88 | 96.4, 99.36 / 96.9, 99.47 |
| GitHubDrive | 96.3, 99.61 / 97.9, 99.75 | 95.5, 99.80 / 97.4, 99.86 | 99.2, 99.86 / 99.4, 99.90 |
| Images | 98.2, 99.86 / 98.6, 99.92 | 97.1, 99.85 / 97.8, 99.92 | 89.0, 98.68 / 89.6, 98.77 |
| Issues | 98.3, 99.70 / 98.7, 99.76 | 97.8, 99.74 / 98.2, 99.79 | 97.4, 99.53 / 97.8, 99.60 |
| Monitor | 98.9, 99.88 / 99.4, 99.91 | 97.5, 99.87 / 97.9, 99.91 | 96.7, 99.59 / 97.1, 99.65 |
| Overcast | 98.5, 99.87 / 99.1, 99.93 | 95.1, 99.79 / 96.6, 99.88 | 98.8, 99.85 / 99.3, 99.92 |
| Printer | 97.4, 99.70 / 98.5, 99.86 | 95.9, 99.83 / 96.6, 99.92 | 97.8, 99.74 / 98.8, 99.88 |
| Shireworks | 98.4, 99.72 / 99.1, 99.90 | 97.9, 99.72 / 98.6, 99.90 | 98.8, 99.77 / 99.3, 99.91 |
| USBImageImporter | 97.4, 99.71 / 98.2, 99.85 | 96.4, 99.76 / 97.3, 99.89 | 91.8, 99.22 / 92.5, 99.31 |
| Visor | 98.5, 99.83 / 99.3, 99.94 | 98.3, 99.83 / 98.9, 99.94 | 99.0, 99.88 / 99.5, 99.96 |

Every one gains in every appearance. Storybook and Playground have no glass and
are unchanged.

Not established:

- the first two pixels inside a slanted or curved edge, by single levels;
- which layer's field an outside pixel reads about an upper layer's corners;
- Tintable where translucent layers overlap (Images, USBImageImporter);
- the dashed ring of Issues, GitHubDrive's stroke and Applications' arrow.

## Strokes, a lower layer's light and Tintable's paints (2026-12-23)

Read from Xcode's flattened images of Logan's documents.

**Strokes of several segments, and of curves,** are drawn as distances to the
centre line, with round ends and joins: coverage is smoothstep(d + 0.5), d the
depth inside the stroke's edge in pixels. The ramp is one pixel wide in every
direction, where the stroke of a single straight segment, and those of circles
and rectangles, keep the ramp of a quad's derivatives (above).

**A lower layer's light** takes its anti-aliasing width from the steps of its
own field over a quad. Only the pixels outside an upper layer see the step from
that layer's field to the one below.

**Tintable makes a shape's paint grey before drawing it**, and the pass over
the layer's raster comes after:

- a plain colour becomes its Rec. 709 luma, a whole number of 255ths, so
  translucent shapes over one another blend greys and not colours. White at 255
  under a purple of 56 at 0.30 is 195.3, and Xcode's 195. The luma's weights
  are halves: (254, 218, 160) is 221.51 with them and 221.47 without, and
  Xcode's 222. All of the 27 solid colours measured come out so;
- a layer's own automatic gradient is that of a grey. The fill becomes the luma
  of its encoded Display P3 and the gradient's two stops are made from it, by
  the rule of any automatic gradient. USBImageImporter's come to 184.65 and
  154.89 (184.67 and 154.89 measured), Images' to 196.73 and 171.70 (196.72 and
  171.70).

The second replaces the greys made of the finished gradient's stops, and was
Images' third of a level.

Tried and rejected, each scoring lower: quads counted from the other parity,
seeds from the alpha of translucent shapes, and opacities rounded to 8 bits.

iOS, every pixel, percent exact and within one level, and the pixels further
off. The section above has the scores before for most:

| Document | Any | Dark | Tintable |
|---|---|---|---|
| AgentUI | 99.7, 99.95, 509 | 98.2, 99.91, 901 | 99.5, 99.94, 610 |
| Applications | 99.4, 99.93, 768 | 98.7, 99.93, 779 | 97.5, 99.64, 3831 |
| GitHubDrive | 98.1, 99.83, 1749 | 97.6, 99.94, 680 | 99.6, 99.97, 369 |
| Images | 98.6, 99.92, 824 | 97.8, 99.92, 812 | 96.7, 99.66, 3598 |
| Issues | 98.7, 99.77, 2417 | 98.2, 99.80, 2060 | 98.8, 99.83, 1740 |
| Monitor | 99.4, 99.92, 814 | 97.9, 99.92, 859 | 97.9, 99.78, 2301 |
| Overcast | 99.1, 99.93, 739 | 96.6, 99.88, 1285 | 99.4, 99.92, 820 |
| Playground | 98.1, 99.88, 1223 | 97.7, 99.88, 1223 | 96.3, 99.59, 4279 |
| Printer | 98.5, 99.86, 1465 | 96.6, 99.92, 841 | 98.8, 99.88, 1269 |
| Shireworks | 99.1, 99.90, 1008 | 98.6, 99.90, 1045 | 99.3, 99.91, 953 |
| Storybook | 93.1, 99.95, 557 | 98.6, 99.95, 538 | 95.1, 99.45, 5805 |
| USBImageImporter | 98.2, 99.85, 1559 | 97.3, 99.89, 1178 | 97.4, 99.81, 1968 |
| Visor | 99.3, 99.94, 599 | 98.9, 99.94, 642 | 99.5, 99.96, 460 |

Not established:

- GitHubDrive's coloured shadow, by single levels;
- the first pixels inside a slanted or curved edge, by single levels;
- the pass itself on gradients' greys in Tintable (since established: see the
  next section).

## Tintable's image and pass, and dashes (2026-12-23)

Read from Xcode's flattened images of seven documents of our own, glass off, on
a plain fill: 2500 cells of greys under translucent black and white, of white
over white and of grey over grey, forty gradients of greys and forty of
colours, and dashed lines, rings and a curve with flat and with round ends. In
Any, ours of the five without dashes are exact but for 0.25% of the coloured
gradients' pixels. This replaces the pass of the earlier sections.

**The image has 8 bits.** In Tintable the shapes, their paints grey, are blended
in halves into an 8-bit image, each rounded to it before the next. (In the other
appearances the image holds halves.)

**An opaque texel** becomes the luma of its colour in linear light, encoded
again: the filter's tables both ways, and

    h(h(0.213 r + 0.072 b) + 0.715 g)

in halves, the weights halves too. Of the weights and orders tried it is the
only one that gives all 256 greys. (Greys alone don't tell the weights: "The
grey pass's weights and the body's alpha" below corrects them.) (The luma was taken of the encoded colour
before, which is as good for a grey and wrong for a gradient's dither.)

**A translucent texel** of colour c and alpha a, whole numbers, becomes

    u = min(255, (255 c floor(65536 / a) + 32768) >> 16)
    grey = (luma(u) a + 127) / 255

What shows the reciprocal: white comes out one level under its alpha for 28
alphas from 145 to 244 and for none of the other 99 from 128 on, which is where
255 a floor(65536 / a) falls short. The tables take no part, but for greys of
178, 190, 213, 219, 231 and 237, a level off.

| Our probe, Tintable | Before | After |
|---|---|---|
| greys under black and white | 99.15 | 99.96 |
| white over white | 74.68 | 99.96 |
| grey over grey | 92.25 | 98.94 |
| gradients of greys | 95.76 | 99.46 |
| gradients of colours | 95.44 | 98.78 |

**Dashes** are distances like other strokes, with the one-pixel ramp. The curve
is flattened first, by the rule for curves, and the dashes are cut from those
lines, each end square to its line. (Not where the path itself starts, and
with slightly more lines than a fill: "Issues' dashed ring" below.) Where the piece at a flat end is shorter
than a pixel the cut is a pixel further out: 0.08 to 0.83 of a pixel do so, 1.05
does not. Of our dashed probes' pixels 187 and 78 are more than one level off,
where 12,744 and 12,362 were.

Corpus effect (iOS, every pixel, percent exact and the pixels more than one
level off), before and after, where it is more than a tenth of a percent:

| Document | Appearance | Before | After |
|---|---|---|---|
| Applications | Tintable | 97.5, 3831 | 99.3, 835 |
| Images | Tintable | 96.7, 3598 | 98.6, 1355 |
| Issues | Any | 98.7, 2417 | 99.1, 1739 |
| Issues | Dark | 98.2, 2060 | 98.6, 1596 |
| Issues | Tintable | 98.8, 1740 | 99.2, 1355 |
| Playground | Tintable | 96.3, 4279 | 99.2, 849 |
| Storybook | Tintable | 95.1, 5805 | 98.9, 524 |
| USBImageImporter | Tintable | 97.4, 1968 | 98.3, 1409 |

The others move by less than 50 pixels either way.

Not established:

- translucent greys of those six values, and the luma of a translucent gradient's
  dither;
- where a dash crosses the seam of a closed path;
- flat ends without dashes, and mitred corners, drawn as tiny-skia's outlines;
- the light about the dashes of Issues' ring.

## Undashed ends, corners and translucent greys (2026-12-23)

Read from Xcode's flattened images of eight more documents of our own, glass
off, on a plain fill: every grey at 27 alphas (6912 cells), gradients at two
alphas and opaque, and seven strokes at four widths with butt ends and mitres,
square ends and bevels, and butt ends and round joints, upright and then turned
17 degrees and scaled by 0.88. This replaces "A translucent texel" above, and
what is said there of flat ends and corners.

**Flat ends, square ends, mitres and bevels are distances too**, with the same
ramps, not outlines filled by area.

- Past a segment's end at a corner, a mitre's distance is the greater of those
  to the two segments' lines; a bevel's is that or the one to the line across
  the corner, whichever cuts more. Joints that turn by less than half a radian
  are drawn round (curves' chords turn by less; nothing between was tried).
- The curves of a stroke with flat or square ends are flattened by the rule for
  curves, a quadratic being made a cubic first. The number of pieces is that of
  the curve at the canvas's scale but not turned. Those of a stroke with round
  ends take more pieces (see the last section).
- A butt end is cut square to the curve itself. A square end is square to the
  last chord and goes on along it.
- One straight line keeps the ramp of an analytic shape where it isn't turned;
  turned, it has the one-pixel ramp.
- That ramp is a pixel by the x term of the stroke's map: turned 17 degrees it is
  1 / cos 17 of a pixel wide (tried from 0.88 to 1.09, the best at 1.045). The
  same term may be the scale curves are flattened at; 0.88 gives the same count
  here. Neither is measured for other angles.

| Pixels more than one level off, Any | Before | After |
|---|---|---|
| strokes, upright | 14,238 | 145 |
| strokes, turned and scaled | 16,584 | 166 |

**A plain colour's grey stays a half in Tintable**: the sum of its Rec. 709
products in halves, red, green, blue, not a whole number of 255ths. Which way
ties go at an alpha of a half shows it.

**A translucent texel is treated as an opaque one is.** Of colour c and alpha a,
in halves:

    x = h(c / a), through the table to linear light
    y = the luma above, through the table back
    grey = round(255 h(y a))

and the 8-bit image that makes is then divided by its alpha and multiplied by it
once more, in whole numbers:

    u = min(255, (255 grey floor(65536 / a) + 32768) >> 16)
    grey = (u a + 127) / 255

The tables show as steps: at an alpha of 253, 170.34 comes out as 171 and 171.34
as 171. The second trip is what takes whites a level under their alpha. It gives
all 127 whites from 128 on, and 5294 of the 5317 different pairs of grey and
alpha measured, where the rule above gave 5124.

| Our probe, Tintable, percent exact | Before | After |
|---|---|---|
| greys at nine alphas, .77 to .99 | 97.10 | 99.63 |
| greys at nine alphas, .2 to .73 | 98.90 | 99.95 |
| greys at nine alphas, .85 to .98 | 96.17 | 99.76 |
| grey over grey | 98.94 | 99.96 |
| gradients of greys at .9 | 93.05 | 97.68 |
| gradients of colours at .7 | 94.64 | 97.24 |

Corpus effect (iOS, Tintable, pixels more than one level off; the other two
appearances don't change, none of the documents having such strokes): Shireworks
996 to 839, Issues 1355 to 1290, Storybook 524 to 481, Applications 835 to 808,
Visor 466 to 441, Playground 849 to 830; the others move by six or fewer.

Not established:

- gradients in Tintable, still up to three levels off in the dither of the
  coloured ones and the translucent ones;
- the outermost pixels of a straight line's four corners at some widths, up to 16
  percent of the coverage off;
- a round-ended stroke with mitred or bevelled corners;
- where a dash crosses the seam of a closed path, and the light about the dashes
  of Issues' ring.

## Gradients: translucent ones and stops between the ends (2026-12-23)

From the same probes (forty gradients of greys at an opacity of .9, forty of
colours at .7, forty of colours opaque), and Storybook's and Playground's
gradients, which have stops at .45 and .8.

- **A translucent gradient mixes its stops times their opacities**, each product
  a half, and the dither is added times the alpha there:
  `h(h(mix) + h(noise) alpha)`, then times the coverage. The colour was mixed,
  dithered whole and multiplied after.
- **The way between two stops** at `o0` and `o1` is a position times a scale less
  an offset, all halves: `h(h(t) h(1 / (o1 - o0)) - h(o0 / (o1 - o0)))`. Taking
  the offset as `h(h(o0) h(1 / (o1 - o0)))` gives the same images; the position
  not rounded, or the colours as a slope and an offset each, don't.

| Percent exact, and pixels more than one level off | Before | After |
|---|---|---|
| greys at .9, Any | 93.85, 4124 | 100.00, 0 |
| greys at .9, Tintable | 97.68, 3558 | 99.67, 318 |
| colours at .7, Any | 94.33, 3676 | 99.81, 19 |
| colours at .7, Tintable | 97.24, 2690 | 99.24, 654 |
| Storybook, Any | 93.12, 557 | 93.83, 34 |
| Storybook, Dark | 98.59, 538 | 99.30, 15 |
| Storybook, Tintable | 98.96, 481 | 99.21, 119 |
| Playground, Any | 98.12, 1223 | 99.04, 527 |
| Playground, Dark | 97.70, 1223 | 98.62, 530 |
| Playground, Tintable | 99.16, 830 | 99.64, 327 |

No other document of the corpus changes.

Not established:

- the luma of Tintable's pass where a texel's channels differ, as the dither
  makes them: about ninety colours in ours come out a level off, whole, always
  where the luma is at the edge of a step of the filter's table and in both
  directions. No linear weights fit them all, nor do any of the orders of
  rounding tried with the published weights (found since: "The grey pass's
  weights and the body's alpha" below);
- four of the eighty stops, saturated colours that Xcode clips to a smaller
  gamut, one channel of each off by about a tenth of a level;
- the red of Storybook's dark automatic background, a level under in 6% of its
  pixels.

## The shadow's tile read back, and round-ended curves (2026-12-23)

From Xcode's images of probes of our own made the same day (one rectangle, or
GitHubDrive's branch, on a mid grey, glass off, with a neutral or a layer-colour
shadow). A layer-colour shadow shows a level of its tile five times as strongly
as a neutral one. Beside a long straight edge a column of pixels has one shadow
colour and a hundred different dithers, which leave a single choice of the four
8-bit numbers in most columns; so the shadow's image can be read off exactly,
and compared with what each way of reading the tile back would give.

- **The tile is read back through a quadratic B-spline**, not bilinearly: the
  weights of the nearest texel and its two neighbours, f of the way across it,
  are (1 - f)^2 / 2, 3/4 - (f - 1/2)^2 and f^2 / 2, on each axis. Bilinear
  reading fell short by 0.1 of the ramp's second difference at a texel's centre
  and by nothing half way between two, which is that filter's excess. Averages
  of a box from 0.4 to 0.7 of a texel were tried: 0.5, the B-spline, is best in
  all five documents. Of 301 columns read off, 21 still differ, most
  within 0.035 of a tie. How Xcode takes the samples can't be told from this (it
  was later: see [Coloured shadows](#coloured-shadows-and-the-splines-two-reads-2026-12-24)).
- **The blur's taps** are read at 256ths of a texel, into halves; their sum is
  kept in more precision than a half. Every stage (the tile drawn, blurred
  across, blurred down, and the shadow's image) is stored in 8 bits: leaving any
  of the four unrounded is worse.
- **The colour is divided by its alpha in halves**, converted, and multiplied
  back in halves.
- **q, the 1024ths a shadow takes away, rounds ties to even**: at alphas of 61,
  65 and 68 of 255 the products are ties exactly, and no other choice of texels
  fits those columns.
- **The curves of a stroke with round ends** are flattened too, by the rule for
  curves with a tolerance of 0.08 of a pixel in place of 0.25: n =
  ceil(sqrt(0.75 m / 0.08)) for a cubic. The displacement of the edge along
  GitHubDrive's branch shows the chords, up to 0.03 of a pixel inside the curve.
  57 chords leave none (under 0.003 anywhere), and 56 and 58 seven times as many
  edge pixels more than one level off, or more; the shadow's tile takes 28.
  Those two bound the tolerance to 0.0786 to 0.0814.

| | Before: exact, over one level | After |
|---|---|---|
| probe: purple rectangle, whole opacity | 98.79, 129 | 99.54, 32 |
| probe: red rectangle, whole opacity | 98.62, 1772 | 99.56, 1260 |
| probe: grey rectangle, whole opacity | 99.10, 50 | 99.68, 10 |
| GitHubDrive, Any | 98.11, 1749 | 99.10, 870 |
| GitHubDrive, Dark | 97.57, 680 | 98.61, 399 |
| GitHubDrive, Tintable | 99.57, 372 | 99.62, 195 |

Every other document with a shadow gains a little, a neutral one being read the
same way: over the corpus the pixels more than one level off go from 45,123 to
42,693.

Not established:

- whether the 0.08 depends on the stroke's width (only one of 63 was measured);
- the last hundredths of a level of the reading back, which decide ties.

### A clipped shape's blend (2026-12-23)

Playground's light and creases, which are drawn through clips, were nearly all
of its pixels more than one level off in Any and Dark. The rule was found by rendering the corpus with each order of
rounding and comparing the images with Xcode's.

- **Over an image of halves a clipped shape's blend rounds twice**: what the
  shape leaves of the image, under * (1 - a), is rounded to a half, and so is
  its sum with the shape's colour. An unclipped shape's is rounded once, after
  the sum; so are the canvas's rims and hairlines, for which rounding twice is
  much worse.
- **Tintable's 8-bit image keeps the one rounding** before its 8 bits: seven
  other orders and precisions were tried, and all are worse.

| Playground | Before: exact, over one level | After |
|---|---|---|
| Any | 99.13, 527 | 99.82, 12 |
| Dark | 98.71, 530 | 99.40, 15 |
| Tintable | 99.64, 327 | 99.64, 327 |

No other document of the corpus changes. Its pixels more than one level off go
from 42,693 to 40,633.

Not established: whether the clip or the gradient is what decides it, since
Playground's clipped shapes have both. Going by the clip is two or three pixels
better.

## A layer's own gradient (2026-12-23)

After the sections above, the body's pixels that still differed from Xcode's
lay in whole rows, all to one side, and only where the layer is painted with an
automatic gradient: its own, or the icon's in Dark. Flat colours had no such
rows. Moving the body's weight, the fill below or the layer's colour by one
last place cleaned some of the rows and never all, so the gradient's own
arithmetic was read from our documents' images: 13 renderings a document, each
with the gradient's way moved by some last places, give the values each row
allows, and formulas were tried against those.

- **The way** is the background's: u = H((y + 0.5 - top) / height), t =
  clamp(H(u H(1 / 0.7) - o)), with o = H(0.3 / 0.7) for a light colour and 0
  otherwise. No offset or other height fits as well.
- **The smoothstep and the mix are floats, rounded once**: l = t t (3 - 2 t),
  H(a + (b - a) l). The background's gradient, Dark's grey one and an SVG's
  keep H(H(a - a t) + b t); with this one each of them is worse.
- **The stops** are the background's halves. Half a last place more or less on
  either multiplies the body's wrong pixels by 1.4 to 11.

| Pixels over one level | Before | After |
|---|---|---|
| AgentUI, Dark | 901 | 480 |
| Printer, Dark | 836 | 416 |
| USBImageImporter, Any / Dark / Tintable | 1402 / 1166 / 1403 | 859 / 749 / 1190 |
| Images, Any / Dark / Tintable | 744 / 804 / 1336 | 414 / 555 / 751 |
| Applications, Dark | 777 | 703 |
| Monitor, Dark | 850 | 647 |
| Overcast, Dark | 1245 | 974 |

No document is worse, and the corpus goes from 40,633 to 35,323.

Not established:

- about one row in fifteen of USBImageImporter's and Images' in Any, most of
  them off by less than a last place of the eased way;
- Printer's Dark, whose body is still 96% exact where the others are 98 to 99%;
- runs of rows in USBImageImporter's and Images' Tintable, all to one side.

## Whole texels' seeds, and the body's edge (2026-12-23)

What was left at body edges and rims was read along straight sides, where a
whole row or column is off together: each was rendered again with the field, the
body's weight or the rim's light moved by one last place, and the one that
cleaned the row named the stage.

- **A whole texel is seeded by the size of its gradient.** A full or an empty
  texel beside an edge has a seed of its own where |g|^2 is over 15 (a straight
  side leaving a whole step has 16), g the Sobel gradient of the alphas. In the
  seeds recorded on 2026-12-07 the 671 seeds of such texels all have |g| / 4 of
  0.96844 or more, with sqrt(15) / 4 = 0.96825, though its larger component goes
  down to 0.716 in corners; the rule before took the step along one axis. Of the
  thresholds tried on the images this is the best too.
- **The body's edge is a mix from the rim's to the inside's**: y = mix(rim,
  inside, clamp(H(d / 25.8))), d = H(H(R - 0.5) 409.6). It was written the other
  way about, inside + (1 - d / 25.8)(rim - inside), which rounds differently.
  Rows of Visor's that had 250 to 490 pixels off have 2 to 4. The constants were
  fitted again: 25.79 and 25.81, 0.799 and 0.8005, 0.6095 and 0.6105 are all
  worse than 25.8, 0.8 and 0.61 (by 20% to 70% of the wrong pixels).
- **The rims' light**, in the order the images fit best, picked by the count of
  exact pixels among some thirty orders: the way through the band H(H(d -
  start) / width); the angle's factor H(n.l H(1 / (1 - cut)) - H(cut / (1 -
  cut))); the light H(H(amplitude) H(H(H(ri ro) decay) angle)). The distance
  itself stays a float (as a half, 47% more rim pixels are wrong; the depth past
  the band's start is a half, see "The rims' two ends"). The choice of
  the first is clear; the angle's gains 2% of the rims' wrong pixels and the
  product's less.

| Pixels over one level: Any / Dark / Tintable | Before | After |
|---|---|---|
| AgentUI | 479 / 480 / 575 | 370 / 361 / 361 |
| Applications | 752 / 703 / 801 | 636 / 570 / 684 |
| GitHubDrive | 870 / 399 / 195 | 807 / 318 / 175 |
| Images | 414 / 555 / 751 | 320 / 323 / 600 |
| Issues | 1717 / 1585 / 1282 | 1555 / 1391 / 1124 |
| Monitor | 754 / 647 / 2235 | 557 / 524 / 2116 |
| Overcast | 595 / 974 / 769 | 533 / 897 / 600 |
| Printer | 1340 / 416 / 1211 | 852 / 257 / 757 |
| Shireworks | 1007 / 1043 / 841 | 728 / 689 / 568 |
| USBImageImporter | 859 / 749 / 1190 | 618 / 438 / 1018 |
| Visor | 598 / 638 / 437 | 270 / 296 / 237 |

Playground and Storybook have no glass and are unchanged. The corpus goes from
35,323 to 26,513.

Not established:

- the rims along curved and slanted sides, where 4 to 8% of the pixels are off
  by a level against 1 to 4% along straight ones (Printer's Dark aside): the
  normals are still a blur fitted to them;
- the right side of Printer's body, which covers 0.0025 more of its column than
  its path says, and whose neighbours are a step of the field nearer the edge;
  every other side of that icon agrees. (Since established: "The field's mask"
  below.)

## The field's distances and normals (2026-12-23)

Read from the passes recorded on 2026-12-07 of one probe document of our own,
rendered at the Mac's sizes: the mask, the seeds, the flood, the distance, the
blurs after it and the field, as images. The body is 824 texels wide in the
largest, then 412, 206 and 103. Only the images were used.

**A distance of less than two texels is to the seed's edge**, not to the seed:
the vector's component along the normal at the seed, with its own sign. From two
on it is the vector's length, + where at least half of the texel is covered. It
is the same inside and outside. Beside a side at 45 degrees every other row of
texels has its nearest seeds 0.71 to either side, so its lengths are too long
(0.833 where the image has 0.441, 1.985 where it has 1.855), and the third row
in is the length again (2.490). Of the 93,404 texels within 40 of the edge all but
117 are exact, and all but 4 of those within two last places. This is why the
exact distance scored better outside: the flood's was missing this.

**The blur the normals are taken from** is a Gaussian of 0.005 of the body's
width, drawn across and then down:

- a pass is no wider than 3.5 texels. What is left of the variance is a second
  pass: 824 has 3.5 and 2.173, and the smaller sizes have one pass (2.06, 1.04,
  0.52). There are two at most: at 1024, where 5.12 would leave a third, the
  icons are best at exactly 3.5 twice (4.95 in all; 4.8 has 15% to 20% more
  pixels off by over a level, 5.12 with its third pass 27% to 41%);
- a tap is two texels read at once, at a whole number of 256ths between them,
  into a half: the texel itself, halved, and its neighbour, then the second and
  third, and so on to ceil(1.5 sigma) taps on each side, four at most;
- weights are the Gaussian's own, 1 / (sigma sqrt(2 pi)) and not divided by
  their sum. The first tap has what the others leave of 0.5;
- the sum is a float, rounded once to a half. How ties go is under [Ties in the
  normals' blur](#ties-in-the-normals-blur-2026-12-24).

| Body | Passes | Texels exact, across / down |
|---|---|---|
| 103 | 0.52 | 918 of 918 / 1227 of 1227 |
| 206 | 1.04 | 1704 of 1720 / 1764 of 1773 |
| 412 | 2.06 | 1500 of 1524 / 1545 of 1581 |
| 824 | 3.5 | 1473 of 1502 / 1495 of 1509 |
| 824 | 2.173 | 1493 of 1518 / 1482 of 1513 |

**The normal** is the central difference of that, over its length:
H(0.5 + 0.5 n), 5900 of 5924 exact in floats. [Which steps are halves](#what-is-worked-out-in-halves-2026-12-24)
leaves fewer.

| Pixels over one level: Any / Dark / Tintable | Before | After |
|---|---|---|
| AgentUI | 370 / 361 / 361 | 79 / 66 / 48 |
| Applications | 636 / 570 / 684 | 442 / 404 / 557 |
| GitHubDrive | 807 / 318 / 175 | 677 / 273 / 137 |
| Images | 320 / 323 / 600 | 186 / 122 / 383 |
| Issues | 1555 / 1391 / 1124 | 1431 / 1262 / 1069 |
| Monitor | 557 / 524 / 2116 | 501 / 481 / 2054 |
| Overcast | 533 / 897 / 600 | 446 / 828 / 463 |
| Printer | 852 / 257 / 757 | 644 / 188 / 581 |
| Shireworks | 728 / 689 / 568 | 272 / 213 / 184 |
| USBImageImporter | 618 / 438 / 1018 | 357 / 164 / 806 |
| Visor | 270 / 296 / 237 | 196 / 195 / 142 |

Playground and Storybook have no glass and are unchanged. The corpus goes from
26,513 to 19,523.

Not established:

- which of a group's layers a texel just outside an upper layer belongs to.
  "Less than a pixel outside", of the field's own halves, is still the best of
  the rules tried (0.88 to 2 pixels, and the length to the seed), but texels
  alike in distance and normal go both ways, and it costs Visor the faint light
  beside its 45 degree sides (since found for those: [half covered
  seeds](#half-covered-seeds-and-slivers-in-the-mask-2026-12-24));
- the number of taps of a pass between 1.04 and 2.06 texels wide.

## The grey pass's weights and the body's alpha (2026-12-23)

**Tintable's luma** weighs a colour by the luminance row of sRGB as ICC profiles
have it, under D50: 0.2225, 0.7169 and 0.0606, each a half, added in the order
the filter's own matrices are (green, red, blue, fused, each step a half). A
grey is the same under any weights that add to one, so these are told by the
dither's texels, whose channels differ by a level. Of 1460 triples seen on at
least twenty pixels of our gradients of colours, all give Xcode's grey. With
0.213, 0.715 and 0.072 some are a level off, such as (176, 177, 177), 176 in
Xcode's. They were what was left unexplained in Tintable's gradients above.

**The body weighs the raster's texel whole.** For the premultiplied texel p and
the body's weight w, a half:

    alpha = H(p.a w)
    c = H(H(p.rgb w) + H(c H(1 - alpha)))

The colour was divided by the alpha and multiplied again, with the weight and
the alpha one factor: a level off along antialiased edges and in translucent
layers.

| Pixels over one level: Any / Dark / Tintable | Before | After |
|---|---|---|
| AgentUI | 79 / 66 / 48 | 78 / 62 / 48 |
| Applications | 442 / 404 / 557 | 441 / 404 / 347 |
| GitHubDrive | 677 / 273 / 137 | 675 / 273 / 137 |
| Images | 186 / 122 / 383 | 184 / 117 / 165 |
| Issues | 1431 / 1262 / 1069 | 1379 / 1098 / 1062 |
| Monitor | 501 / 481 / 2054 | 499 / 479 / 460 |
| Overcast | 446 / 828 / 463 | 447 / 828 / 462 |
| Playground, Tintable | 327 | 7 |
| Printer | 644 / 188 / 581 | 643 / 188 / 580 |
| Shireworks | 272 / 213 / 184 | 262 / 201 / 182 |
| Storybook, Tintable | 119 | 7 |
| USBImageImporter | 357 / 164 / 806 | 348 / 163 / 258 |
| Visor | 196 / 195 / 142 | 195 / 191 / 142 |

The corpus goes from 19,523 to 15,574. Our probes of greys, glass off, are exact
in both appearances.

## Issues' dashed ring (2026-12-24)

A ring of radius 42, 22 wide, dashed 16 and 14 with flat ends. Its dashes' ends
were turned by up to 5 degrees and some a pixel out, and the light follows them.
Each of the 18 ends was drawn turned by -5 to 5 degrees from the curve's
direction there, and moved by 0 and a pixel, and the turn that gives Xcode's
pixels about it read off. The directions found lie on a grid of 9 degrees, 4.5
off the start: the ends are square to chords, ten a quarter, where the rule for
fills gives nine.

- **A stroke's curves have a tolerance a little under a fill's**: 0.2420 to
  0.2462 of a pixel in place of 0.25, 0.244 here. It gives this ring its ten
  chords, our probes' rings of radius 130.5 and 180 the 16 and 19 they had, and
  this ring's shadow, in a tile 0.234 of the size, the five it had. (Since
  established: it goes by the pen's width, "Strokes' chords by the pen" below.)
- **The path's own ends are square to the curve**, as without dashes: the dash
  the ring starts with is level, not turned by half a chord. With this no pixel
  about that end is more than a level off.

| Pixels over one level | Before | After |
|---|---|---|
| Issues, Any | 1379 | 544 |
| Issues, Dark | 1098 | 502 |
| Issues, Tintable | 1062 | 506 |
| probe: dashed lines and rings, flat ends | 119 | 81 |

No other document changes; the corpus goes from 15,574 to 13,587.

Not established:

- where a dash crosses the seam of a closed path;
- the tolerance of a stroke with neither dashes nor round ends: it is taken to be
  the same, and no document we have tells.

## The field's mask, small paths and the shadow's layers (2026-12-24)

Read from Xcode's flattened images of documents of our own: four discs whose
layers start on even and odd pixels, 57 with cards, rings and dashes, of which 12
are Printer's outline with one thing changed at a time and most of the others
cards by the dozen at every fraction of a pixel and size, with the glass on and
off. Each rule was
found by drawing the shapes with the alternatives and keeping the one that
leaves the pixels exact.

- **A shadow's image is rounded after each layer.** The layers' tiles are drawn
  one over the other into 8 bits; the sum was rounded once before.
- **The mask the distance is flooded from is an image of its own**, drawn from
  one texel outside the layer's raster on each side. The two by two quads an
  analytic edge's ramp is measured over are so the other ones of the raster's:
  with a layer that starts on an even pixel they start on odd ones.
- **It keeps analytic shapes and small paths in 8 bits**, and large paths in halves.
- **It is drawn as a rectangle of the layer's bounds**, itself an analytic shape.
  Where the outermost side of a layer lies between pixels, that column's or row's
  coverage is taken twice: a side at 0.3 of a pixel leaves 0.3 times
  smoothstep(0.3), 0.065. An inner side at the same fraction, of a shape that
  another in the layer reaches past, is drawn once. This is Printer's right side.
- **A small path is measured at every pixel its edge touches.** The rule known
  before, that an edge picks one pixel a row or a column and the others are full or
  empty by their centres, is that of large paths. A path is small when the bounds
  of its points, rounded out to whole pixels, take fewer than 16,384 of them:
  129 by 127 is small, 128 by 128 and 128 by 127.5 aren't, nor 100 by 163.7. The
  points include those off a curve, and the bounds are of the whole path: a small
  dash in one path with a long bar is large. With this none of the pixels of six
  documents of small cards and paths is more than a level off, where 417 to 1,968
  were.

| Pixels over one level, Any | Before | After |
|---|---|---|
| probe: card 740.3 wide, corners cut | 6614 | 9 |
| probe: Printer's outline | 1073 | 74 |
| probe: that a third of a pixel down | 2810 | 47 |
| probe: that 0.27 to the right | 2597 | 42 |
| probe: 96 cards, no glass | 1968 | 0 |
| probe: 96 cards of other radii, no glass | 1610 | 0 |

The corpus, in pixels more than one level off:

| | Any | Dark | Tintable |
|---|---|---|---|
| AgentUI | 78 to 54 | 62 to 64 | 48 to 48 |
| Applications | 441 to 201 | 404 to 188 | 347 to 184 |
| GitHubDrive | 675 to 492 | 273 to 114 | 137 to 57 |
| Images | 184 to 172 | 117 to 109 | 165 to 157 |
| Issues | 544 to 127 | 502 to 100 | 506 to 154 |
| Monitor | 499 to 180 | 479 to 168 | 460 to 179 |
| Overcast | 447 to 162 | 828 to 303 | 462 to 107 |
| Printer | 643 to 200 | 188 to 130 | 580 to 214 |
| Shireworks | 262 to 170 | 201 to 135 | 182 to 125 |
| USBImageImporter | 348 to 333 | 163 to 158 | 258 to 257 |
| Visor | 195 to 185 | 191 to 184 | 142 to 125 |
| VisorIsomer | 186 to 176 | 195 to 188 | 138 to 128 |

Together it goes from 13,587 to 13,336 with the shadow's rule, 10,212 with the
mask's quads and bits, 7,587 with its rectangle and 7,190 with small paths.

### Strokes' chords by the pen, and arcs

75 dashed rings and 25 open arcs of our own, glass off, each drawn with
several numbers of chords and the number read off that leaves its pixels exact.

- **A stroke's tolerance is 5 / w of a pixel, 0.25 at most**, w the pen's width in the
  path's own units. Rings of radius 41.4 to 64.5 change their number at the
  radii of 0.25 for pens of 4, 8 and 14; between 0.1656 and 0.1672 for one of 30
  (5 / 30 is 0.1667); between 0.1311 and 0.1321 for one of 38 (0.1316). This
  replaces both of the fits above: 0.244 (Issues' pen is 22: 0.2273) and round
  ends' 0.08, which was GitHubDrive's pen of 63 (0.0794). The ends don't matter.
  That the width isn't scaled is that branch's shadow, in a tile 0.234 of the size.
- **A stroked `<circle>` is four curves**, one a quarter. usvg's path of one has more.
- **An arc in a path's data is a curve for each quarter turn from where it
  starts, then one for the rest**: 120 degrees are 90 and 30, not 60 and 60, nor
  30 and 90.

| Pixels over one level, Any | Before | After |
|---|---|---|
| probe: 16 rings whose dashes meet at the seam | 3327 | 167 |
| probe: 25 dashed rings of radius 16 to 66 | 4586 | 64 |
| probe: 25 open arcs with flat ends | 3164 | 49 |

No document of the corpus changes: none has an arc over a quarter, and their
pens' chords were those of the fits.

The distance to the outline itself is needed only for the texels no seed reaches,
and is now worked out for those alone: a disc's document takes 7 seconds in place of 38.

Not established:

- small paths used as clips are taken to be so by their rings' bounds;
- a dash of 1.4 pixels that ends at the seam of a closed path, which Xcode starts a
  pixel earlier (0.5 as the short ends above, 2.9 as it is);
- the pen's width under a transform inside the SVG;
- which layer has the texels just outside an upper one.

## Ties in the normals' blur (2026-12-24)

From the same recorded images of our probe document as the field's distances: the
blur's input and output of each pass at 824, compared texel by texel. All but a
few of the texels the rules above got wrong lay within 0.02 of a last place of
half-way between two halves. They are common: beside a straight side the distance
is an even slope, each pair of taps has the same sum, and an odd sum halved is a tie.

- **A read between two texels rounds a tie away from zero.** A store takes the even
  one. Of 1,280 texels of the first pass with one tap on a tie, rounding to even
  misses 152, towards zero 304 and away from zero none; of 3,046 in the second,
  136, 288 and none.
- **The sum is added up in 32 bits, a pair of taps at a time from the middle out**,
  each pair's sum multiplied and added in one step. With the weights a last place
  or so from ours, all of the 12,364 near ties of the passes of 2.173 come out as
  recorded. Added from the outside in, the best weights found leave 152 in 1,200
  wrong; multiplied and added in two steps, 58.
- **The table of seeds' lengths is read at 256ths of a texel** too.

| Pass at 824 | Texels | Wrong before | After | With weights fitted to the pass |
|---|---|---|---|---|
| 3.5, across | 44,634 | 876 | 512 | 228 |
| 3.5, down | 70,108 | 716 | 512 | 268 |
| 2.173, across | 35,004 | 618 | 422 | 4 |
| 2.173, down | 57,572 | 2,190 | 1,156 | 0 |

The corpus's pixels more than a level off go from 7,190 to 6,623. Every document
has fewer or as many in each appearance except AgentUI's Dark (64 to 68).

Not established:

- the weights' last places. Ours are the Gaussian's in doubles, rounded to 32 bits,
  and for 2.173 the recorded ones are one, one, one and two or three away;
- why 51 of the 475 odd sums in the passes of 3.5 go to the odd half. No weights
  within the last places searched explain them in any order of adding four pairs.

## What is worked out in halves (2026-12-24)

Two sources. The first is the recorded images of our probe document used above, with
the seeds, the flood and the distance replayed one at a time, each from Xcode's own
image of the one before. The second is the Juicebox project's measurements of how the
Mac's GPU rounds: small kernels of its own run through the public Metal API, their
inputs and outputs. From it come how a read adds up its texels, `normalize` of a half
vector and the blend into 8 bits. Each was kept only where our recorded images or the
corpus agree. No shader of Apple's was read for either.

Below, H rounds to a half and F to 32 bits.

- **A read between texels of halves** drops what each texel times its weight has
  below 2^(E - 17), E being the largest of their exponents (the texel's plus the
  weight's), and rounds the sum to a half, a tie away from zero. It can show
  only where the texels' signs differ.
- **A read between texels of 8 bits** is to a sixteenth of a level, a tie up.
- **The seeds' gradient is added up in halves**, a texel at a time, the middle
  one first: -2 left, - top left, + 2 right, + top right, - bottom left, + bottom
  right; and -2 top, - top left, - top right, + 2 bottom, + bottom left, + bottom
  right. So the component along a straight side isn't quite zero, in a pattern
  that gives the order away. The normal is H(g H(1 / sqrt(H(H(gx gx) + gy gy)))).
  Of 6,164 recorded seeds 6,155 are exact, where 4,039 were.
- **The flood adds nothing**: from the recorded seeds every texel is exact.
- **The distance to a seed's edge** is along the gradient over its length in
  floats, not along the seed's rounded normal.
- **The field's red** is H(F(0.5 + F(d / S))), S its scale, exact on all of the
  117,000 texels compared. The blur starts from H(F(0.5 + F(d / S)) - 0.5): all of
  22,328 texels two or more from their seed, and 4,487 of 4,504 nearer.
- **The field's normal** is of differences that are halves, 55,617 of 55,646 exact.
- **An analytic shape's ramp** is t = H(t), H(H(t t) H(3 - 2 t)). A disc's
  recorded edge has 1,762 of 2,348 texels exact, where it had 1,088. A stroked
  circle or box is still in floats: with halves Issues' ring has about 100 more
  pixels off, which says that its distance or width is not yet right.
- **A layer of the shadow is blended** as H(t + H(d) H(1 - a)), into 8 bits.

The corpus's pixels more than a level off, in all, go from 6,623 to 6,533 with the
reads, the seeds and the blend, 6,247 with the field and 6,225 with the ramp.

| Any / Dark / Tintable | Before | After |
|---|---|---|
| AgentUI | 53 / 68 / 44 | 57 / 62 / 44 |
| Applications | 182 / 181 / 164 | 164 / 163 / 147 |
| GitHubDrive | 488 / 112 / 56 | 440 / 83 / 40 |
| Images | 147 / 96 / 143 | 138 / 86 / 132 |
| Issues | 119 / 99 / 149 | 114 / 98 / 156 |
| Monitor | 175 / 168 / 175 | 175 / 167 / 162 |
| Overcast | 156 / 294 / 99 | 146 / 310 / 93 |
| Printer | 194 / 121 / 196 | 179 / 111 / 180 |
| Shireworks | 128 / 116 / 94 | 114 / 108 / 84 |
| USBImageImporter | 302 / 135 / 230 | 278 / 119 / 217 |
| Visor | 166 / 161 / 106 | 164 / 161 / 106 |

Not established:

- the rest of the disc's edge. What is left acts like an edge up to 0.0002 of a
  pixel away, by more than the last place allows and not by one shift; the
  distance in 32 bits, in five systems of coordinates, doesn't explain it;
- why a disc's field still differs from Xcode's most 5.5 to 6.5 pixels in. One level
  of a mask's texel moves its seed by a place, and that a distance by a whole one.

## Half covered seeds, and slivers in the mask (2026-12-24)

From one probe document of our own: 64 small shapes over a square, 32 with a side at
every 32nd of a pixel and 32 squares, each turned further than the last. Its image
by Xcode was compared with ours texel by texel, and the texels off by most were
sorted by the seed their distance is from.

- **Beside a texel half covered, the distance is to the seed** (its vector's
  length), not to the seed's edge, when the side is at the texel's centre or up to
  about 0.0018 of a texel outside it: 128 of 255, not 127. The square turned by 45
  degrees passes through texels' corners, so every texel along it is such a one,
  and the next one out is 1 from its seed and 0.7071 from the side. Xcode has it
  outside the square, which reaches less than 1. A bound of 0.0015 leaves the
  corners of that square wrong and one of 0.002 spoils two of another's. Visor's
  45 degree sides are the same case.
- **A path that is an upright rectangle is one in the mask too**, with its ramp;
  only the raster had it so.
- **A sliver doesn't count in the mask.** Where a path covers less than a 384th of a
  texel, or all but that, the mask has none or all of it, and the seed goes. Of
  the texels whose seed's coverage rounds to 254 of 255, one of some 4,700 is over
  two levels off below 0.9973, and 54 of 1,190 from 0.997315 to where ours rounds
  up, 0.9977. The first is where the coverage as a half passes 1 - 1/384. For the
  empty end 0.0026 is the best bound; 0.0025 and 0.0027 are worse. The raster
  keeps its slivers. No other byte is rounded otherwise than to the nearest: a
  bias of 0.03 of a level is already worse.

| Probe, pixels over one level: Any / Dark | |
|---|---|
| before | 806 / 985 |
| with half covered seeds | 702 / 877 |
| and rectangles | 544 / 686 |
| and slivers | 374 / 481 |

| Any / Dark / Tintable | Before | After |
|---|---|---|
| AgentUI | 57 / 62 / 44 | 51 / 57 / 41 |
| GitHubDrive | 440 / 83 / 40 | 440 / 82 / 40 |
| Images | 138 / 86 / 132 | 138 / 87 / 132 |
| Shireworks | 114 / 108 / 84 | 115 / 110 / 84 |
| Visor | 164 / 161 / 106 | 52 / 62 / 39 |

The corpus goes from 6,225 to 5,657.

Not established:

- why the length is used there. Seeds a little inside their texel's centre aren't
  affected, by 12 pixels of the corpus and the probe;
- the bounds more closely than given.

## Coloured shadows, and the spline's two reads (2026-12-24)

From Xcode's images of the probes of
[The shadow's tile read back](#the-shadows-tile-read-back-and-round-ended-curves-2026-12-23),
one rectangle in several colours, and of our corpus. That a read between texels of
8 bits is to a sixteenth of a level is from Juicebox's measurements of a Mac's GPU
through Metal's public interface.

- **A layer-colour shadow is drawn in two steps**, of its texel's alpha a and its
  colour rgb, not times its alpha: with k = H(0.5 o) a, not yet rounded, q =
  round(1024 F(k)) / 1024, and then H(H(c - q) + rgb H(k)), the product not rounded
  before it is added. q from a k already a half leaves Overcast 166 pixels more than
  a level off, where the unrounded one leaves 103.
- **Its tile is an image of 8 bits, in Display P3, from the start**: each shape's
  paint is converted, and blended into 255ths. A neutral shadow's is as it was.
- **The B-spline is taken in two reads on each axis**, four in all. One is between
  the texel before the nearest and the nearest, the other is the texel after alone.
  With f of the way across the nearest,

      s = H(1 - H(f^2 / 2))
      p = (3/4 - (f - 1/2)^2) / s, to 256ths: how far on to the nearest
      mix(after, H(read at p), s)

  across, then down. Each read is to a sixteenth of a level, then a half. Down
  before across is worse, as are sums in floats. Beside the red rectangle 92 pixels
  are more than a level off so, and 257 or more with p over an s not rounded. With
  that p itself a half there are 101, but 264 in GitHubDrive where this has 245.

| Probe, pixels over one level | Before | After |
|---|---|---|
| red rectangle, whole opacity | 1217 | 92 |
| purple rectangle, half opacity | 279 | 101 |

| Any / Dark / Tintable | Before | After |
|---|---|---|
| AgentUI | 51 / 57 / 41 | 35 / 56 / 38 |
| Applications | 164 / 163 / 147 | 154 / 160 / 146 |
| GitHubDrive | 440 / 82 / 40 | 245 / 78 / 40 |
| Images | 138 / 87 / 132 | 112 / 82 / 129 |
| Issues | 114 / 98 / 156 | 96 / 92 / 152 |
| Monitor | 175 / 167 / 162 | 142 / 150 / 129 |
| Overcast | 146 / 310 / 93 | 68 / 280 / 84 |
| Printer | 179 / 111 / 180 | 151 / 105 / 165 |
| Shireworks | 115 / 110 / 84 | 114 / 108 / 84 |
| USBImageImporter | 278 / 119 / 217 | 252 / 117 / 213 |
| Visor | 52 / 62 / 39 | 48 / 58 / 37 |

The corpus goes from 5,657 pixels more than a level off to 4,976: 5,529 with the
blend and its tile, 5,063 with the two reads, and the rest with s in halves.

Not established: what is left beside the coloured rectangles, which lies where a
stage is close to a tie.

## The last level (2026-12-25)

An icon without `Flattened` has to be Xcode's at every pixel, so these are the
causes of pixels one level off. The output's dither is known for every pixel
(`output.rs`), so each pixel of Xcode's image bounds the value it was made from to
one 255th; a thousand pixels of one value pin it to a unit or two of 65,535. The
error's mean over a region says the same of a small shift: 257 (ours - Xcode's)
averages to it, in those units.

- **The profile's own curve.** An sRGB or Display P3 profile keeps its curve's
  numbers as 16.16 fixed point, and a fill's colour goes through that curve
  both ways, in single precision after. It puts Storybook's red stop, the one a table
  step low before, on its step: 62,675 wrong pixels to 242. macOS's public
  `CGColorCreateCopyByMatchingToColorSpace` rounds the same colour the same way.
- **Dark's hairline is drawn before the colour filter**, as Any's over a dark fill
  is, not in a pass after it. Of Playground's 4,711 wrong pixels in Dark, all but
  297 were on the hairline, and none of the 92,000 pixels that only rims cross.
- **What the filter gives is cut to 0 to 1.** Tintable's black is dithered about 0,
  and the filter's matrix brings one channel's negative noise into the others.
  Xcode's values at all 32 x 32 texels of noise, three channels each, are the
  filter's cut to 0; the 195 of 3,072 that were a unit off are right.
- **A layer's gradient multiplies its smoothstep out**, in halves:

      d = H(b - a)
      H(a + H(t H(H(3 (b - a)) - 2 d t)) t)

  t is the way down as before. (Until 2026-12-26 this said H(3 d), three times the
  rounded difference; the two differ in one channel of a few colours.) The rounding leaves the last colour up to a
  few units in the last place off the one asked for, always by whole units of the
  first colour's, and that is how it was found: solid fills, and the first colours of
  light gradients, have no shift, and the last colours of 25 of 49 swatches do. Of
  forty orders this one alone is right at every value of four gradients of our own
  (250,000 pixels, three channels); the next best misses 2,250.

Wrong pixels of the corpus's 14 different icons, of 14,680,064 an appearance:

| | Any | Dark | Tintable |
|---|---|---|---|
| Before | 83,325 | 121,223 | 22,581 |
| After | 16,116 | 28,645 | 10,094 |

No image has more than before.

### Icons of random colours and shapes (2026-12-25)

Thirty icons drawn by a script from a seed chosen once these four rules were
pushed (one or two groups, one to three layers of overlapping rectangles,
circles and curves placed to a hundredth, random fills, shadows, translucency and
lighting), compiled once by Xcode 27.2 and compared once: of 94,371,840 pixels, 3,103,382
wrong before and 2,414,824 after (97.4% exact, where the corpus is 99.88%); 85 of
the 90 images better, 3 the same and 2 worse (one in Tintable by 3,122 pixels, one
in Any by 737).

What was wrong was in what those icons have and the corpus doesn't. Three rules
read off the same images, so not an untouched result:

- **Tintable's grey of a gradient's stop is that of the stop's own colour.** A
  saturated colour's top stop is clipped, and the gradient of the colour's grey
  misses that: 0.0584, 0, 1 has its top at 65.6 of 255, not at 67.6. The luma
  is summed as an SVG colour's is and goes through the fill's chain, whose tables
  cut it to about a level, where a solid fill's was rounded to a 255th: greys of
  220.1 and 210.4 are drawn as 221 and 211. Each fill's grey was measured on its
  own, by drawing it a hundredth brighter and dividing the images' difference
  by that one's: 41 of 42 are right to a twentieth of a level, 30 were before.
- **An SVG gradient's box is that of the shape's points**, a curve's control points
  too, as in a vector image set (`svgfills`): a curve that reaches from 237 to 679
  between control points at 163 and 753 is painted from 163 to 753. A
  stroke's is as before; no icon of ours has one.
- **A layer's image starts at whole pixels of its bounds in single precision**, those
  of a circle or a rectangle worked out in double precision first. A circle about 395.71 of
  radius 204.71 starts at 191 and was drawn from 190, its dither a row off;
  Playground's turned ribbons, 0.00002 short of 224, do start at 223.

Wrong pixels of the thirty, of 31,457,280 an appearance:

| | Any | Dark | Tintable |
|---|---|---|---|
| Before | 1,142,060 | 1,087,117 | 874,205 |
| The first four rules (untouched) | 715,363 | 862,788 | 836,673 |
| These three as well | 327,423 | 464,106 | 107,669 |

The corpus's images are the same with these three as without, and of 306 of older
probes 2 are better and none worse.

Thirty more by the same script, from a new seed chosen once these three were
pushed too, compiled once and compared once with all seven: 1,275,712 wrong
pixels before and 509,550 after (98.65% to 99.46% exact); 81 of the 90 images are
better, 7 the same and 2 worse (by 1,798 and 1,382 pixels, both in Any).

Left, in the order of their pixels: layer-colour shadows, the rims of a rectangle that
is all of its group (its field is a fifth of a pixel off), and shadows a unit off.
The next section has them.

## Rectangles, boxes and shadows' paints (2026-12-26)

Read from Xcode 27.2's flattened images of documents of our own: 21 and 60 probes
with one thing changed at a time (rectangles at hundredths of a pixel, two in a
group, solid and gradient fills, swatches of gradients' stops), the older ones, and
the sixty random icons above. Each rule was found by drawing the shapes with the
alternatives and keeping the one that leaves Xcode's pixels exact.

- **One cause made three random icons worse in the last round**: the way down of a
  layer's automatic gradient takes three times the difference before it is rounded
  to a half, not after (the formula above is corrected). The last colour was missed
  by 16 to 22 of 65,535 in one channel, which the dither spreads over a tenth of the
  pixels:

  | Wrong pixels, Any | Before #683 | #683 | Now |
  |---|---|---|---|
  | 96208, icon 12 | 9,053 | 10,851 | 1,169 |
  | 96208, icon 21 | 9,424 | 10,806 | 2,365 |
  | 95861, icon 16 | 11,894 | 12,631 | 1,215 |

- **A gradient's `objectBoundingBox`** is the box of the drawn points, control points
  too, in pixels, taken back to the shape's own space; a stroke's is its outline's.
  For an upright shape it is what it was; a turned one's gradient is longer.
- **A gradient's stop out of Generic RGB's gamut** is clipped there with the
  profiles' colorants in full (65,536ths; five decimals before) and what the way back
  leaves a little below 0 is kept. Tintable sums the stop's linear light in halves, as
  it does a plain colour's components.
- **A layer-colour shadow's tile is painted in Display P3** from the start: a fill's
  colour isn't taken through sRGB, and gradients are interpolated there.
- **A filled layer is one shape under a rectangle.** The coverage of the layer's
  shapes is merged in halves, multiplied once by that of the rectangle of its bounds,
  and painted once. This was known of gradients on the canvas, each shape on its
  own; it holds in the shadow's tile for a solid fill as well. A layer that is one
  plain rectangle has no such mask, in either place.
- **A plain rectangle alone in its group fills every pixel it touches in the
  distance field's mask**, so its glow and rims start from whole pixels; so does the
  lowest layer's in a group with individual lighting. It doesn't where its near
  side plus its size, in single precision, comes to more than an epsilon of the
  size past its far side: this parts all of 45 `<rect>`s and six paths, and
  foretold four moved ones. In a layer of several shapes only rectangles on whole
  pixels, all four sides, fill theirs, to the corners, where the ramp of others leaves
  a corner's texel 0.84 full. A grid of 49 touching squares had a glow about each
  crossing in ours: 1,296,390 wrong pixels in its three images, 2,598 now.
- **In a group lit as one** each layer's shapes are taken through that layer's bounds in
  the field's mask, but for the sides that are the group's own.
- **A rounded corner's radius** is read where its curve first reaches the side; the
  SVG reader may split the curve in two.

Wrong pixels in 14,680,064 an appearance (the corpus) and 31,457,280 (each thirty):

| | Any | Dark | Tintable |
|---|---|---|---|
| Corpus, before | 16,116 | 28,645 | 10,094 |
| Corpus, after | 16,116 | 23,831 | 10,094 |
| Seed 95861, before | 327,423 | 464,106 | 107,669 |
| Seed 95861, after | 67,947 | 89,838 | 27,032 |
| Seed 96208, before | 197,273 | 246,041 | 66,236 |
| Seed 96208, after | 58,286 | 66,501 | 23,668 |

Two images have more than before: icon 20 of seed 96208, by 3 pixels in Any and 4 in
Tintable. Both seeds helped to find the rules, so neither is an untouched result.

What is left lies along edges: of the corpus's pixels on flat ground 0.04% are
wrong, of those on a strong edge about 1.2%.

### Forty more random icons, untouched (2026-12-26)

By the same script, from a seed (43518) chosen once these rules were pushed, compiled
once by Xcode 27.2 and compared once: of 125,829,120 pixels 1,425,350 were wrong
before and 344,028 are after (98.87% to 99.73% exact). 100 of the 120 images are better,
18 the same and 2 worse: icon 22 in Tintable, by 338 pixels (1,081 to 1,419, though fewer
of them over one level), and icon 8 in Tintable, by one.

| Wrong pixels | Any | Dark | Tintable |
|---|---|---|---|
| Before | 607,949 | 641,000 | 176,401 |
| After | 160,612 | 139,100 | 44,316 |

A tenth of what is left is one image: icon 2 in Any, 37,928 pixels, 35,273 of them over
one level (41,588 before). The middle one of the 120 has 1,838. No image, of these or
of the corpus's, is right at every pixel.

## White backgrounds and quads (2026-12-26)

Read from Xcode 27.2's flattened images: 81 icons of our own, one square or disc over
backgrounds at and about white, and the older probes and random icons.

- **Over a white background Any's lines are others.** A layer's edge highlights
  have the strengths 0.2 and 0.04, not 0.3 and 0.08, and the icon's own edge gets a
  dark hairline: the light one that a dark background has, in black, at 0.8 of its
  alpha (0.12 on the outermost row, 0.031 on the next). Dark and Tintable are as ever.
  It is a switch, not a slope: greys up to 0.99 are drawn as any colour is, those from
  0.991 as white. What counts is the HSL lightness of the colour in Display P3, once
  rounded to three decimals: over 0.99 is white. 1, 1, 0.98 is (0.9909) and 1, 0.98,
  1 isn't (0.9896); this parts all 81. A plain fill and an automatic gradient do the
  same.
- **A component over 1** counts as 1 (1.05 thrice is drawn as white is; one icon).
- **A shadow tile's quads start at the layer's own corner**, taken to the nearest
  texel, not at a fixed one. An edge's ramp is measured over two by two texels, so
  the start decides how full a corner's texel is. It was read off each corner of three
  probes by setting that texel to every value and keeping the one that leaves the
  corner's shadow exact; then every icon with one shadow layer was drawn with the four
  possible starts.
- **The merged coverage of a filled layer's shapes is an image of its own**, whose quads
  start a pixel outside the layer's bounds, in the tile and on the canvas. A layer of
  one shape has no such image. Of the random icons with one such layer 18 are changed
  enough by the start to tell, and all 18 agree.
- **A gradient's stop below 0 in Generic RGB is clipped however little it is**:
  #0C0000's green is 0.00007 under. Above 1 the leeway stays, for white.

### Forty more random icons, untouched (seed 88903)

The rules were pushed (32d61abb) before the seed was picked. Xcode compiled the icons
once, they were compared once, and no rule has changed since.

| Wrong pixels | Any | Dark | Tintable | All | Exact |
|---|---|---|---|---|---|
| Before (#684) | 331,887 | 167,844 | 49,137 | 548,868 | 99.564% |
| With these rules | 322,913 | 157,564 | 48,139 | 528,616 | 99.580% |

88 of the 120 images are better, 22 the same and 10 worse, by 60 pixels at most:
`U88903x03` (Any 2,544 to 2,604, Dark 4,658 to 4,714, Tintable 2,186 to 2,203),
`U88903x22` (Any 569 to 578, Dark 793 to 836), `U88903x19` (Any 2,647 to 2,655, Dark
2,749 to 2,776), and by one pixel `U88903x07` and `U88903x23` in Any and `U88903x17` in
Tintable. Half of what is left is in three images whose causes aren't known:
`U88903x18` in Any (174,852) and `U88903x24` in Any and Dark (45,004 and 44,764). The
middle image has some 1,650 wrong pixels.

## Backgrounds and layer fills of every kind (2026-12-26)

Read from Xcode 27.2's flattened images of 96 documents of our own: backgrounds and
layer fills in sRGB, Display P3 and grey, of one colour and of two, straight and
turned, opaque and translucent, each given to Any and Dark (a layer's to Tintable too).

- **A background's direction isn't drawn.** Nine orientations of one gradient, turned,
  upside down and ending inside the icon, gave the same flattened image, as did three of
  an automatic gradient. (The layers' data keeps the orientation, and the system draws
  from that.)
- **Two colours run evenly** from the icon's top to its bottom, with the clamp and the
  smoothstep the automatic gradient has, but without its 70%: that stretch belongs to
  the automatic gradient alone.
- **Dark draws a background of its own the way Any draws its**, with Any's rules for the
  hairline over a dark one and for highlights over a white one. A gradient counts as
  white if either colour does.
- **A background's alpha isn't drawn**: one at half is drawn as the opaque colour.
- **A Display P3 colour is taken as it is**, its components to three decimals and at most
  1; a grey is the sRGB grey of the same number (0.6 is 153).
- **A layer's own fill does follow its orientation**, within the layer's bounds. Its
  alpha goes to the shape, a gradient's to each colour. Past its end a gradient of two
  colours is the second colour itself, where the automatic gradient's sum comes out a few
  units in the last place off: a layer turned to end inside its bounds had 6,570 wrong
  pixels with the sum and has 704 with the colour, three automatic ones 1,851 with the
  sum and 6,054 with the colour.

54 more documents, most over light backgrounds that are Xcode's to darken, give what a light
layer takes in Dark:

- **It takes the background's fill whatever its kind**, over the layer's own bounds and
  with the orientation the background itself is drawn without. It is the layers' data's
  rule, so a layer with a translucent fill of its own passes its first colour's alpha on
  (117,370 wrong pixels before, 1,728 with it).
- **Every shape is filled in a layer drawn in a fill of its own**, whether the fill is
  given or the background's: a white outline comes out as a solid shape (82,947 wrong
  pixels before, 1,784 with it), and so does a path with neither fill nor stroke.

### Forty random icons of these kinds, untouched (seed 11959)

The generator now draws backgrounds, layer fills, settings by appearance and style
sheets in about the proportions of 78 real documents, and scales or moves two layers in
five. The rules were pushed (83046ed1) before the seed was picked; Xcode compiled the
icons once, they were compared once, and no rule has changed since.

| Images | Before (#686): wrong pixels, exact | With these rules |
|---|---|---|
| 75, of the 25 icons that compiled before | 47,085,911, 40.127% | 1,368,880, 98.259% |
| 45, of the 15 that did not | - | 535,682, 98.865% |
| All 120 | - | 1,904,562, 98.486% |

Of the 75, 52 are better, 23 the same and none worse. The middle image has 6,213 wrong
pixels, where the last such check had some 1,650: a scaled layer is what costs. In Any
the 28 icons with one have 11,505 in the middle, the 12 without 902. The worst are
`U11959x01` in Tintable (365,915: its only layer is hidden there, and it is drawn flat, with
a warning) and `U11959x04` (123,826 in Any, 120,975 in Dark).

The layers' data of all 40 is Xcode's, byte for byte.

Three probes run beside this check found that a shape without paint lights the glass of
a layer without a fill of its own too. The next section has it.

## Unpainted shapes, opacity, scales, wide strokes and the canvas's edge (2026-12-26)

Read from Xcode 27.2's flattened images of 104 documents of our own, one thing changed
at a time, and of nine icons of Logan's own. Counts are wrong pixels of 1,048,576 in Any
unless they say otherwise.

- **Every shape lights the glass**, whether its layer paints it or not: a `fill="none"`
  path without a stroke has rims and a glow in the background's colours.
- **A layer in a fill of its own drops every SVG opacity**: `opacity`, `fill-opacity`
  and `stroke-opacity`, a shape's or a group's. In one without, a group's opacity is
  its only shape's; over several shapes it is applied to them as a whole, which isn't
  measured, so such a layer is drawn flat, with a warning.
- **A scaled layer is drawn at its scale from the corner rounded down**, not at its size
  rounded. Fitting a triangle's edges gave 0.7999 and 0.9299 for scales of 0.8 and 0.93
  about corners of 102.02 and 35.04, where the rounded sizes are 0.79980 and 0.92969.
  Ten layers at scales whose size isn't whole went from 2,324 to 15,931 wrong pixels to
  30 to 1,488.
- **A stroke painted with a gradient is its outline, filled.** The outline is the one
  Core Graphics' public stroking call returns (`cgstroke`). A curved 5-px stroke had
  3,104 wrong pixels drawn from its distance, and has 18.
- **A rounded rectangle's stroke is a line along its curves**, as a circle's is, not the
  distance from its corners' centres: one of 40 px about corners of 96 had 5,531, and
  has 867.
- **A flat end is looked for no further than the pen reaches.** Its line went on without
  end before, and cut a wide stroke that came back beside it: 60 px wide, 7,526 before
  and 898 now.
- **Bounds are taken to the last digit** for round pens and for view boxes that single
  precision doesn't quite centre: a stroke that ends on a whole pixel started its raster
  a pixel early, which put the dither out of step (130,683 wrong pixels in one icon).
- **At the canvas's edge**: shapes may run over it. A side on it, over it or a pixel
  inside it isn't lit. What lies beyond casts no shadow. Dark's hairline, and Any's over
  a dark fill, show only where the layers leave the edge bare. Of ten shapes on or over
  the edge all but the grazing ones have 57 to 1,034 (a corner over it had 5,940).

**Not Xcode's yet**, and said so in a warning: a curve that runs nearly along the edge
within three pixels of it (a disc touching it: 2,304; one of radius 560 across it:
11,523), a rectangle one pixel inside two sides (44,312), and a side more than one pixel
and less than three inside the edge (two pixels: 8,964 for one side, 95,619 for all four;
one pixel or three on one side: 356 and 412). The last was found by a probe run beside the
check below, and only its warning was added after it.

### Forty random icons of these kinds, untouched (seed 4453)

The generator now also draws shapes without paint, SVG opacity, strokes with gradients and
round corners, shapes over the edge and small view boxes. The rules were pushed (cc3894bc)
before the seed was picked; Xcode compiled the icons once, they were compared once, and no
rule that draws has changed since.

| Images | Before (#687): wrong pixels, exact | With these rules |
|---|---|---|
| 68, drawn with glass before | 2,543,927, 96.432% | 310,058, 99.565% |
| 52, drawn flat before | 44,059,478, 19.195% | 1,930,588, 96.459% |
| All 120 | 46,603,405, 62.963% | 2,240,646, 98.219% |

111 images are better, 9 the same and none worse. The middle image has 2,560 wrong pixels;
528,425 in all are off by more than one step. The worst, none of which gives a warning:

- `U4453x30`, `x34` and `x38` (25,354 to 62,097 in each image but `x30`'s 12,877 in
  Tintable): a layer that is scaled or moved, with a shape that runs over the SVG's own
  canvas. Xcode's images show it cut at the layer's canvas, with a rim along the cut. We
  draw what lies beyond, up to 241 steps off.
- `U4453x10` in Dark (63,844): several shapes under a fill of 5% opacity, up to 17 steps
  off. Not explained.
- `U4453x00` (568,690 in Any): off by one or two steps over most of the canvas, 460 pixels
  by more than four. Not explained.
- `x08`, `x11`, `x32` and `x37` (up to 79,237): not looked into.

## A layer's own canvas, translucent fills and rasters off the icon (2026-12-26)

Found by the untouched check above and read from Xcode 27.2's images of 41 more documents
of our own. Counts are wrong pixels in Any.

- **A layer is cut at its own canvas**, the SVG's, where scaling or moving it brings that
  inside the icon. Its light runs along the cut. The coverage of a shape there is its own
  times that of the rectangle the canvas takes at the layer's exact scale: at nine scales
  the last column's share of the shape is 3x² - 2x³ of the part x of it that is covered,
  as an upright rectangle's side is, to within 0.011. Where the layer has a fill of its own the
  rectangle counts twice: 0.42 and 0.28 for shares of 0.65 and 0.53. The shadow is cut there too.
  24 documents with a curve cut so had 5,996 to 19,057 wrong pixels with the outline cut
  by itself, and have 303 to 2,731.
- **A layer's fill paints its shapes once**: a translucent one isn't darker where they lie
  over each other. `U4453x10` in Dark went from 63,844 to 1,001.
- **What lies off the icon is no part of a scaled group's raster**, so its dither starts
  from the icon's edge, or the raster's extra pixel beyond it. `U4453x08` went from 59,935
  to 5,590.

### Forty random icons of these kinds, untouched (seed 11033)

The generator is the one of seed 4453. The rules were pushed (3a72a095) before the seed
was picked; Xcode compiled the icons once, they were compared once, and no rule has
changed since.

| Images | Before (#689): wrong pixels, exact | With these rules |
|---|---|---|
| 118, drawn with glass | 3,129,006, 97.471% | 1,573,888, 98.728% |
| 2, drawn flat with a warning (every layer hidden) | 731,830, 65.104% | the same |
| All 120 | 3,860,836, 96.932% | 2,305,718, 98.168% |

24 images are better, 96 the same and none worse. The middle image has 2,630 wrong pixels;
572,826 in all are off by more than one step. The worst drawn with glass, none of which
gives a warning:

- `U11033x26` in Any (400,191): off by one step nearly everywhere, 3,130 by more.
- `U11033x01` (122,829 to 226,053, up to 179 steps in Any): four layers of fills and strokes
  over each other in a scaled group. Not explained.
- `U11033x30` (22,622 to 41,516) and `x35` (13,298 to 17,240): an unpainted circle that
  stands out of its layer's painted shapes. Xcode's images show its glass there, ours
  don't.
- `U11033x10` and `x02` in Dark (50,248 and 34,458): not looked into beyond a gradient's
  shapes being where `x10` differs.

## Unpainted shapes that stand out, and a glass body past the edge (2026-12-26)

Found by the last two untouched checks, whose images picked the rules.

- **A shape without paint counts in the bounds a layer's light ends at.** In a group lit as
  one shape these were its painted shapes' alone: a circle standing out of them lost its
  glass. `U11033x30` went from 41,492 wrong pixels to 3,346 in Any, `x35` from 17,240 to
  4,461, and `x02` in Dark from 34,458 to 3,949.
- **The drawn raster still starts at the painted shapes**, and its dither with it: started
  at all of them, the gradient of `U11033x27` goes from 4,788 wrong pixels to 70,657.
- **The body of translucent glass falls off over the part of its group on the icon**, not
  over all of it: `U4453x00`, whose layer ends 20 pixels below the icon, went from 326,013
  to 44,674 in Any.

### Forty more random icons, untouched (seed 11727)

The rules were pushed (ea9afa9f) before the seed was picked; Xcode compiled the icons once,
they were compared once, and no rule has changed since.

| Images | Before (#691): wrong pixels, exact | With these rules |
|---|---|---|
| 115, drawn with glass | 953,890, 99.209% | 859,587, 99.287% |
| 5, drawn flat with a warning (every layer hidden) | 3,194,274, 39.074% | the same |
| All 120 | 4,148,164, 96.703% | 4,053,861, 96.778% |

10 images are better, 107 the same and 3 worse, by 2, 7 and 29 pixels. The middle image has 3,449 wrong pixels. `U11727x00` went from 40,365 to
9,714 in Any. The worst drawn with glass, none of which gives a warning:

- `U11727x35` in Dark (142,495, up to 108 steps): four layers with fills of their own for
  Dark, one automatic. Not looked into.
- `U11727x03` in Any (86,067, up to 38 steps) and Tintable (33,267): two translucent groups.
- `U11727x16` in Dark (53,931), and `U11727x10` (35,055 to 38,554).

## Pixels where edges meet, and an SVG's colours in a layer-colour shadow (2026-12-26)

Read from Xcode 27.2's flattened images of our own icons and probes, by drawing them with
the alternatives and keeping the one that leaves Xcode's pixels exact. A GPU's rule for
lines is public.

- **An edge also selects the pixel it starts in**, where that point lies in the diamond
  |dx| + |dy| < 0.5 about the pixel's centre. A steep edge selects a pixel per row and a
  shallow one a pixel per column; where a curve turns from one to the other, in the middle
  of a round corner, neither may pass the centre of the pixel they meet in. This is how a
  GPU draws lines (the diamond-exit rule). Taking every pixel an edge starts in is worse
  in five of nine of our icons, better in one and the same in three.
- **An SVG's plain colour goes into the shadow's tile** through the filter's table, sRGB to
  Display P3 in single precision, and the table back. The matrix was taken in halves
  before: #2060E0 has a green of 94 of 255 in Xcode's tile, not 95. Four squares in four
  colours had 298 wrong pixels of 5,704 looked at in their shadow, and have 18. None of the eleven
  other ways tried left fewer than 298. A fill of the layer's own isn't taken through the
  tables: that is worse in four of five probes.

### Left: the shadow of a layer with a gradient

In Dark a light layer takes the icon's gradient, and its layer-colour shadow is one level
off in about 1% of its pixels (0.8% to 1.7% of those further than 34 px from the shapes in
Overcast, a white square and NimbusDeviceUtility; most of the wrong pixels those icons
have). A plain dark red square has none in 4,171, so the blur and the blend are right and
the tile's colours aren't quite. Measured, and not enough:

- The way it is drawn now (stops in Display P3, mixed there, the fill's noise from the
  tile's corner) is better than mixing in sRGB and converting each texel, with noise or
  without, and than no noise, in all five documents tried.
- The gradient's place is right: a quarter of a texel either way is worse for an SVG's
  gradient and changes little for the others.
- Other stops do better, each icon its own: NimbusDeviceUtility goes from 112 to 37 of
  4,100 with the lower stop's green a tenth of a level down and the upper's three tenths;
  Overcast from 47 to 34 with the upper blue 0.7 up; the square from 53 to 42. No rule
  tried gives all of these: stops through the tables take NimbusDeviceUtility from 112 to
  63 and Overcast from 54 to 152, and by calculation a colour kept to five decimals rather than three
  moves them by a tenth of a level at most.
- No start of the 32x32 noise stands out: of all 1,024, with the fitted stops, Overcast's
  and NimbusDeviceUtility's best are different ones though their shapes are the same.

### Forty more random icons, untouched (seed 92218)

The rules were pushed (125044f9) before the seed was picked; Xcode compiled the icons once,
they were compared once, and no rule has changed since.

| Images | Before (#692): wrong pixels, exact | With these rules |
|---|---|---|
| 116, drawn with glass | 690,197, 99.433% | 681,581, 99.440% |
| 3, drawn flat with a warning (every layer hidden) | 1,097,745, 65.104% | the same |
| `U92218x19`, Tintable: grey in Xcode's catalog (below) | not comparable | not comparable |

48 images are better, the others the same and none worse. The worst drawn with glass, none
of which gives a warning: `U92218x38` in Dark (135,259) and `U92218x04` in Any and Dark
(67,946 and 70,419). Not looked into.

**A Tintable image stored as grey.** For some documents Xcode stores the 1024 Tintable image
as two grey renditions for each device in place of one in colour: 8 bits of grey and alpha
(GA8, colour space 2), and beside it halves (GA16, colour space 6, gamut attribute 1). 140
documents of our own were compiled with Xcode 27.2 to find what the two hold and when they
are written: one or two groups, plain, gradient and automatic fills, and a hole through to
the background with glass on and off.

- **What they hold** is settled. The 8-bit one is the green of the image this actool draws,
  and the 16-bit one the luminance of its Display P3 16-bit image, encoded as sRGB and rounded
  to a half: every pixel of both in 44 of the 52 grey ones, and of the halves in two of
  three older references. The other eight (four with a hole and glass, four of two groups)
  are ones this actool draws a little otherwise: 8 to 161 pixels, and 70,432 with a hole one
  pixel wide, which isn't looked into.
- **When** is settled at the ends only. Let *off* be the furthest apart any pixel's channels
  are in the 16-bit sRGB image, of 65,535:

  | off | groups | grey | colour |
  | --- | --- | --- | --- |
  | 0 | any | 6 | 0 |
  | 1–143 | one, covering the icon | 38 | 0 |
  | 1–143 | one, with a hole | 4 | 1 |
  | 1–143 | two | 4 | 35 |
  | 162 and more | any | 0 | 52 |

  Halves near white are 32 apart, so nothing falls between 143 and 162. What tells the 4 of
  two groups from the 35 wasn't found: not the largest difference of any two channels, signed
  or not, in the halves, in Display P3 or in sRGB, encoded or linear or against the pixel's
  own value; not how many pixels are off; not a colour only the 35 have by our own drawing,
  nor more unequal pixels in Xcode's; nor the shape, shadow, specular or translucency.

So an image grey in every pixel is written as the two; the six of these are Xcode's in texels,
headers, attributes and compressed length. One up to 150 off is written in colour, as before, with
a warning that Xcode may store it in grey, which strict mode refuses. The limit is on the
difference and not on the share of pixels that differ, because the share says nothing: grey
probes have up to 63% of theirs off, colour ones as few as 0.25%.

## Display P3 colours in an SVG (2026-12-30)

`color(display-p3 r g b)` was painted black where the layer has no fill of its own. Learned from 37
documents of our own (seed 101): 158 flat swatches (fills and strokes, among them components below 0
and above 1 in sRGB), 18 gradients, and shapes drawn with glass beside twins of them in plain sRGB.

- **Xcode takes the P3 colour**, not the sRGB one given beside it for older readers (each of ours had
  quite another colour there).
- **The colour** is taken to sRGB as a document's colour goes to Display P3, the other way: the
  profiles' curve, the matrix in single precision, the curve again, and it stays outside sRGB where it
  lies there. Through the filter's tables, as before, a third of the swatches were a level off.
- **Tintable's grey** is the sum of the Rec. 709 luma of that colour uncut, in halves in the order
  red, green, blue: of seven orders and roundings the only one that gives every swatch. Cut to sRGB
  first it was up to 39 levels off.
- **Tintable's layer image** is in halves where a group has a plain colour far enough outside sRGB, and in
  8 bits otherwise ("Which of Tintable's images are in halves", below).
- **A gradient's stop** is clipped to Generic RGB as an sRGB one is.
- **A layer-colour shadow's tile** takes the P3 colour as it is.

Only this spelling was measured: `color(display-p3 r g b)`, in small letters, with three numbers. What Xcode makes of
an opacity after a slash, percentages, `none`, capitals or a space after the bracket isn't known, nor of CSS's other
colour functions (`color(srgb …)`, `lab()`, `oklch()`, `var()` and so on). usvg fills all of them black and leaves a
stroke out, so a document whose shown layers have one is refused, and the error names the colour.

### Thirty-seven more documents, untouched (seed 202)

22 documents with Display P3 colours, 66 images, and 15 twins in plain sRGB. The rules were pushed
(cb883c12) before the comparison; Xcode compiled the documents once, they were compared once, and
no rule has changed since. "Before" is main (ba79ad84) on the same documents.

| Images | Before: differing pixels, by more than a level | With these rules |
|---|---|---|
| Seed 101, the 66 learned from | 31.42%, 29.13% | 0.48%, 0.030% |
| Seed 202, the 66 untouched | 33.70%, 30.34% | 1.47%, 0.035% |

All 158 swatches of the untouched set are Xcode's at their centres, in all three appearances. Three of
the 66 images are Xcode's in every pixel, in either set; before, none was.

**What isn't exact yet**, and gives a warning with its measured size:

- **Tintable, glass shapes with Display P3 colours.** The untouched set's 15 images had 98,499 differing pixels, their
  sRGB twins 15,067, most in two documents, large parts of whose shapes were a level off. Since solved (next
  section): on a newer untouched set the 15 have 10,337, their twins 9,521, and none more than 3,480.
- **Gradients with Display P3 stops**: up to 14,351 pixels of an image, nearly all by a level; in one
  Tintable image 1,175 of 6,874 by more.
- **Layer-colour shadows** of Display P3 shapes: up to 16,298 pixels of an image, the twin's 7,814.

The largest single difference is 124 of 255 (194 in seed 101), in documents whose twins reach 117 and 186.
The background of `H202x0` in Any was a level off in green over most of the image, its twin's too (691,584 pixels):
that one had nothing to do with Display P3 (next section).

## Colours beside a step, the rims' angle, and which images are in halves (2026-12-30)

**A document's colour** (a fill, a gradient's stop, and what Tintable makes grey) goes from sRGB to Display P3 by sRGB's
textbook formulas, not by the profiles' curve: its components read to three decimals, `((x + 0.055) / 1.055)^2.4`,
the matrix, and `1.055·y^0.41667 - 0.055`, the exponent 1/2.4 cut to five digits, all in single precision (`converted` in
`src/glass.rs`: the decode's scale and offset fused, the matrix red first, fused). Tintable's grey is the luma of that in halves, as before.

*How it was found.* A colour's component picks one of the filter's 4,096 steps, so each colour measured says on which
side of a step it lies. Three earlier rules had the profiles' curve and rounded the numbers of its inverse in different
ways. Each gave all colours seen so far and failed on the next ones:

| Rule | Untouched colours it failed on |
|---|---|
| whole numbers (before December 30) | 7 of 1,055 values |
| 1/g in 65,536ths | seed 52711: a background a level off in 92,365 pixels; seed 40917: a fill of 144, five levels |
| the inverse a curve of its own, greys by whole numbers | seed 71503, below |

Seed 71503 has 471 colours, 435 of them with a grey, two thirds of them picked where those three rules disagree
([icon-colours/seed-71503.tsv](icon-colours/seed-71503.tsv) has what the third rule gave for each, written before Xcode
compiled them). Whole images compared, the third rule had:

| Picked | Fills right | Greys right |
|---|---|---|
| at random | 144 of 144 | 144 of 144 |
| where the rules disagree on the fill | 74 of 108 | 107 of 108 |
| where they disagree on the grey | 172 of 180 | 78 of 180 |
| known cases | 3 of 3 | 3 of 3 |

and of 36 backgrounds 8 wrong, over up to 757,637 pixels. The largest difference was 5 levels.

Then each colour's steps were read from its pixels: the renderer drew every triple of steps near the expected one, and
the triple that gives Xcode's pixels is the colour's. That bounds the 1,413 components of the 471 colours from both sides. With
the textbook decode and any curve after it, no two of them contradict each other, at 405 steps seen from both
sides; with the profile's decode they do. Fitting the inverse's three numbers freely left a small region, with 0.055,
1.055 and 0.41667 in it. What each change of one thing gets wrong:

| Changed | Fills, of 471 | Greys, of 435 |
|---|---|---|
| nothing | 0 | 0 |
| the exponent 1/2.4 | 59 | 103 |
| 0.416667 | 56 | 96 |
| 0.4167 | 99 | 77 |
| 0.41666 | 69 | 103 |
| the profile's decode | 60 | 103 |
| the decode in double precision, the matrix green first | 0 | 0 |
| each operation rounded by itself, not fused | 0 | 2 |
| the straight part's end at 0.03928, not 0.04045 | 0 | 1 |

*Precision* was told by the way back: 180 Display P3 colours in SVGs (seed 61757, untouched), which go by the same formulas with
the matrix the other way. With the decode in double precision 171 were Xcode's in every pixel, and nine a level or two off,
all of them among the 12 picked where single and double precision disagree. In single precision, as above, no square's mean is off. Of the orders the
operations can have, a few others do as well; the last three lines of the table rest on a grey or two.

**The rule is fitted to these colours, not tested by them.** The test is a new set, [icon-colours/pick.py](icon-colours/pick.py)'s
with seed 90533: picked where the rule and such rivals disagree, on both sides of the straight part's end, at 0 and 1, and at
random. [icon-colours/seed-90533.tsv](icon-colours/seed-90533.tsv) has the colours and what the rule gives. They were
picked before Xcode compiled any, when the rule had its decode in double precision ("single" was then the rival's name). What the rule gives was
written again when that changed, for 18 of the colours, with Xcode's images still unopened. (Seed 71503's file was written by the script as it
was at 43195487.)

*The test*, opened once, at 6b361a19. A colour is right if no pixel of its square differs:

| Picked | Fills right | Greys right |
|---|---|---|
| at random | 144 of 144 | 144 of 144 |
| beside the straight part's end | 26 of 26 | 26 of 26 |
| 0 and 1 | 8 of 8 | 8 of 8 |
| where the rule and a rival disagree on the fill | 105 of 108 | 108 of 108 |
| where they disagree on the grey | 179 of 180 | 172 of 180 |
| known cases and a document's own Display P3, not untouched | 7 of 7 | 7 of 7 |

Of 36 backgrounds 28 are right in every pixel, all 18 random ones among them; 8 have one to five pixels one or two levels off.
**So the rule isn't exact yet: 12 of 932 values are wrong,** by a level or two over the whole shape. Eleven of them were picked where
single and double precision disagree, and one where `inverse` does. All 12 lie within 2^-23 of a step, as part
of the component: the last binary place of single precision. The numbers in the formula aren't in doubt, only how each operation is rounded. What the rivals get wrong of the same
932 values, a wrong one of ours counted as right for a rival only if it moves the way Xcode's pixels do:

| Rule | Fills, of 466 | Greys, of 466 |
|---|---|---|
| the rule | 4 | 8 |
| each operation rounded by itself | 5 | 11 |
| the decode in double precision, the matrix green first | 10 | 13 |
| 0.03928 | 29 | 34 |
| the exponent 0.416667 | 49 | 71 |
| 1/2.4 | 51 | 75 |
| 0.4167 | 54 | 52 |
| `inverse` | 57 | 74 |
| the profile's decode | 67 | 106 |
| `whole` | 69 | 95 |
| 0.41666 | 79 | 113 |

Until the rounding is found, a colour within four times that of a step gives a warning, which names it (`beside_a_step` in
`src/glass.rs`): all 12 do, 40 values of the set that are right, and by calculation 85 of 100,000 random colours. Seed 90533 is used up; another order of rounding needs a set of its own.

*The way back,* a Display P3 colour of an SVG to sRGB, is `converted` too, with the matrix the other way. It is fitted to 504 flat
colours of ours, 324 looked at before and the 180 of seed 61757, picked by [icon-colours/pick_p3.py](icon-colours/pick_p3.py): each square's
mean is Xcode's to 0.4 of a level (channels under 1.2 levels left out, where the way to 8 bits adds up to 0.6). By the profile's
curve 36 of the 324 are off by more than 0.3. [icon-colours/seed-61757.tsv](icon-colours/seed-61757.tsv) has what the rule gave with its decode
in double precision, written before Xcode compiled any. Beside a step it is no more certain than the other way: of 216 colours picked there
(two thirds of seed 33143, below), compiled by Xcode after the rule was fixed, 28 are a level or two off in Any and Dark, and one in Tintable, in a
group whose grey is kept in halves. Such a colour gives the same warning (`p3_beside_a_step`): it names all 28 and 186 of the 188 that
are right, and by calculation 66 of 100,000 random colours.

*On untouched colours:* seed 84407, 360 colours picked by [icon-colours/pick_wide.py](icon-colours/pick_wide.py)
([icon-colours/wide-84407.tsv](icon-colours/wide-84407.tsv)) before Xcode drew them, compared once after our images' hashes and the names the
warning gives were pushed ([icon-colours/wide-84407-drawn.tsv](icon-colours/wide-84407-drawn.tsv)). All 288 that weren't picked beside a step
are right in every pixel in Any, Dark and Tintable: random ones, ones of three decimals, in a `style` attribute and as a stroke's colour. Of 72 picked beside a
step 58 are, in Tintable all, and the warning names the 14 others. In the icon with strokes 10 pixels of each image are off by up to
38 levels: Xcode paints the pixel diagonally outside a stroke's corner at x = 206 where another shape lies 12 pixels above or below, not
at the same corners of the other columns. Not explained yet, and not about colours.

**The rims.** Each step of the angle and of the falling off inside the edge is rounded to a half, in the
order found by trying the orders on 460,000 pixels whose inputs we know: the dot product of the edge's
normal and the light, `h(h(nx·h(0.7071)) + ny·h(0.7071))`; the angle `(dot + 0.309017) / h(1.309017)`, cut to
0 to 1 (a thousand of 1,001 on the second rim); the fall `h((1 - h(d)) + h(d)·h(1 - t))`, where `t` is
the depth past the rim's start by its width; and the rim `h(h(fall·angle)·h(strength))` (inside the band; "The rims' two ends"
has the whole of it). Of the second rim's
4,603 pixels that didn't come out, 3,996 now do; about 1,600 of the 460,000 are left on the two.

### Which of Tintable's images are in halves

A group's layer image is in halves if a plain colour, of a fill or a stroke, in one of its shown layers
without a fill of its own lies far enough outside sRGB: its red below -0.25 or above 1.03, its green below
-0.2, or its blue below -0.1 or above 1.02, encoded, as halves. A Display P3 colour's green can't be above 1.017,
which stays in 8 bits. Before, any Display P3 colour counted, so an image whose colours lie inside sRGB, or
a little outside, was drawn too precisely, and large parts of a shape came out a level off.

Found by halving the way between a colour that does it and one that doesn't, along 84 lines through
the colours (three gave no answer). The shape counts wherever it lies: off the canvas, under another,
fully transparent or a pixel wide. These don't: a hidden layer, a layer's own fill, a gradient's stops,
the icon's fill, another group.

### Fifty-one documents, untouched (seed 40917)

22 kinds as above with 15 twins, ten with colours near the limits, and four icons of 36 flat fills, 153
images. The rules were pushed (782d72f9) before Xcode's outputs were opened, and compared once.

| Images | Differing pixels, the most of an image | by more than a level |
|---|---|---|
| Tintable, glass shapes with Display P3 colours (25) | 3,480 | 1,472 |
| the same shapes in sRGB (15) | 3,384 | 1,471 |
| Tintable, 144 flat fills (4) | 17,938 | 0 |
| Any and Dark, all (102) | 7,951 | 1,973 |

Every image has Xcode's precision. The 17,938 are one square of the 144, a level off: the grey of
`srgb:0.86642,0.47344,0.43600` is 143, ours 142. The other three such icons are 22 off. (Since solved, above.) Four of the 153
images are Xcode's in every pixel: **icons aren't exact yet.** The largest difference is 54 of 255, in a
document whose twin reaches 52.

Two forms are drawn flat, as before, and off by more: a group part glass and part flat, and a layer with an
opacity (both measured since: "Opacity, and glass on some layers only"). In Any and Dark some colours outside sRGB (linear -0.05, 0.36, 0.13, say) are a level off over a
whole shape: the 15 documents' largest image has 7,951 differing pixels, its twin 1,321. That gives a
warning too, which these shapes hadn't had.

## Which rounding: a set picked to tell (2026-12-30)

Seed 33143 is 48 icons of our own with colours picked close to a step, by the exact formula and by no rule's prediction
([icon-colours/hard.py](icon-colours/hard.py)). A third of them (icon number % 3 == 2) is held back and not looked at. From the
other two thirds, 644 fills and 150 Display P3 colours show on which side of the step Xcode's value lies.

**No rule came out.** 2,490 sequences of steps were scored: ways to write the base, five powers (exact, exact with the double's
exponent, logarithm and exponential in steps to base 2 and e, and the polynomials measured for vImage), single and double precision, the
matrix fused in every order or not, the last line fused or in steps. A tie with the step counted as above it, and once more as below (which
is worse: 76 at best).

| | fills wrong, of 644 | P3 wrong, of 150 |
|---|---|---|
| the rule in use | 92 | 26 |
| the best for fills: `exp2(g * log2 x)` in single precision, twice; the matrix fused, blue first; the last line fused | 64 | |
| the best for P3: decoded in double, the matrix plain, the polynomials, the last line fused | | 20 |

The two best are different sequences, and neither is close to right, so neither is used. The colours beside a step keep their warning. Seed
66772, the test for such a rule, has been drawn by Xcode and stays unopened.

*Where they miss*, for a later idea:

- Channels: no difference. The rule in use misses red 21 of 195, green 37 of 222, blue 34 of 227; the best 22, 20 and 22.
- Direction: the rule in use misses 59 of 380 where Xcode is below the step and 33 of 264 where it is above. The best is the other way
  round, 18 and 46.
- Distance: 59 of the 92 misses of the rule in use are within one last place of the step, 41 of the best's 64.
- Value of the step, misses of the rule in use (Xcode above, below): under 0.09 3 and 3 of 28; 0.09 to 0.125 5 and 12 of 46; 0.125 to 0.18 3 and 4 of 53; 0.18 to
  0.25 7 and 15 of 74; 0.25 to 0.5 11 and 10 of 211; 0.5 to 1 4 and 15 of 232.
- The best sequence from 0.25 to 0.5: 24 of 211 with Xcode above and 2 below; from 0.5: 10 and 2 of 232.
  Below 0.25 its misses go both ways, 12 and 14 of 201. So above 0.25 it is a little too low.
- Seen as a spread around the exact value, in last places of single precision: Xcode's value is about half a place low and scatters by 0.15 to
  0.5 for encoded values above 0.5, and is one or two places low and scatters by one or two between 0.09 and 0.25, where taking 0.055 away
  leaves fewer places.
- No single step is always missed: the most is three of three at 25.14 of 255, always with Xcode below; both rules miss it.

## The edge's line (2026-12-30)

Xcode draws a thin line along the icon's outer edge: white in Dark and over a dark background in Any, black over a white one. In Dark, 27
of its pixels were a level off in every flat icon; over a dark background 18 to 42 were a level or two off, over a white one 18 to 32.

*The rule.* The line's alpha is a number with more places than the half we had captured. What is under it is kept by one minus the whole
alpha, rounded to a half once: `h(1 - a) * c + h(a)` in white, and in black `h(1 - a * h(0.8)) * c`, where the product isn't rounded on
its own. The missing part of `a` shows only where it changes what that rounds to. `HAIRLINE_REST` in `src/glass.rs` has it for 40 groups of
up to eight mirrored places, in 32nds of the half's last place; everywhere else the captured half does.

*How it was measured.* Only from Xcode's images of our own icons: ten white backgrounds (seed 23733) and 39 with one of 15 dark ones
(seeds 71503 and 90533) in Any, and the system's in Dark. For each place we asked which alphas within the rounding of its half (32nds from -15 to 15)
give Xcode's pixel in all 50 images. All 255 places that were wrong somewhere have such alphas, a range without gaps for each group
of places with the same half, and the table has the middle of it. White and dark backgrounds ask for the same alpha: at (35, 105) both
need one and the ranges overlap. The values are measured, not calculated from the line's shape; nothing in the table lies outside the half
that was captured before.

| wrong pixels of the line's 10,516 | ten white images | 39 dark | the system's dark |
|---|---|---|---|
| the captured half | 212 | 891 | 27 |
| with the missing part | 0 | 0 | 0 |

(The first row has the product by `h(0.8)` too. As it was, with 0.8 rounded after the product, the white ones had 242.)

*Ruled out.* That mirrored places have the same alpha: in 93 groups the captured halves differ by a place or more, and for 35 of those no
single alpha fits. That the last places could be left out over white: `h(1 - h(0.8 * a))` leaves 12 groups wrong. Not rounding one minus
the alpha at all: nearly every place is wrong then.

**On untouched icons all of it is right.** Seed 72170 is 30 icons with 20 dark, six white and four other backgrounds, picked by
[icon-colours/edges.py](icon-colours/edges.py) before Xcode drew them ([icon-colours/edges-72170.tsv](icon-colours/edges-72170.tsv)). The rule was
frozen at 23484c8b and the hashes of our 90 images pushed ([icon-colours/edges-72170-drawn.tsv](icon-colours/edges-72170-drawn.tsv)) before
Xcode's were opened, once: every image is the same in every pixel, Any, Dark and Tintable. These icons are one background colour and one grey
square without glass, at 1024 on iOS; they say nothing about glass, gradients or colours beside a step.

## A stroke's corners (2026-12-30)

Until now every upright stroke had one kind of edge, and beside many of them a pixel or more at each corner was wrong, by up to 237 levels, without a
warning.

*The rule.* `d` is a pixel's distance inside the stroke's edge, and its cover `smoothstep(d / width + 0.5)`. Xcode has two widths:

- **A pixel, always:** a `<rect>`'s stroke, whatever its place, unless it is a square.
- **What `d` changes by over the pixel's 2x2 block**, counted from the layer's corner: a square `<rect>`, a rectangle written as a `<path>` or
  `<polygon>`, a line. At a corner whose block lies outside, that is two pixels, so the pixel diagonally outside has 40 of 255, and one just inside
  214. The stroke is therefore drawn a pixel further than its bounds.
- A line whose sides all lie on whole pixels has the first width too: no soft pixel at all. Four of our lines didn't (below).

*How it was measured.* Only from Xcode's images of our own icons: 24 of the 48 in [icon-strokes](icon-strokes) (`pens.py` with seed 5151,
and `steady.py`), white on black, 842 strokes. Each stroke's corner pixels were compared with the levels the two widths give there. Where the two differ, 37 of 40
`<rect>`s agree with the first in every such pixel, and the other three in all but one or two, 3 levels off at most; the two squares that can show it, and the paths and lines off
whole pixels, agree with the second. That squares are apart is seen from those two and from 77 in older icons, all of one size (104, with a pen of 40).
All of this is a fit to opened sets.

*What isn't settled*, each with a warning that says how large it is:

- **A line on whole pixels with the soft edge all the same**: from 72 to 206 (134 wide), from 90 to 157 (16 wide), from 79 to 176 (32 wide)
  and in older icons from 80 to 228 (124 wide), along either axis, wherever it lies across. 201 others have none, among them ones as long, further on. A rounding in single precision would do that. Ruled out, against
  the 215 lines whose block can show it: the ends, or the middle and half the length, taken to the layer's or the canvas's units and back in six orders;
  a direction made by dividing by the length, in four. Each corner is one pixel, off by up to 42 levels.
- **A corner in the very middle of a pixel**, of a line, a path or a square: `d` is 0 and so is the width, and the last place of a distance decides.
  Xcode's pixel is nothing in most, and full, half or between in others. Off by up to all 255 levels, one pixel a corner.
- **Edges at other fractions of a pixel**: an eighth of the soft pixels are one to three levels off. Rounding the ramp in halves in seven
  orders doesn't help, so it is the distance that is rounded.

| strokes of the 24 icons | | same before | off by more than 3 levels before | same now | off by more than 3 now |
|---|---|---|---|---|---|
| `<rect>`, whole or half pixels | 70 | 11 | 59 | 70 | 0 |
| `<rect>`, other fractions | 15 | 0 | 15 | 2 | 0 |
| `<rect>`, square | 3 | 1 | 1 | 2 | 0 |
| path or polygon, whole pixels | 38 | 7 | 31 | 34 | 0 |
| path or polygon, half pixels | 40 | 4 | 36 | 18 | 22 |
| path or polygon, other fractions | 23 | 0 | 23 | 4 | 0 |
| line, whole pixels | 341 | 295 | 46 | 327 | 14 |
| line, half pixels | 133 | 112 | 21 | 125 | 8 |
| line, other fractions | 64 | 11 | 16 | 12 | 1 |
| line, turned | 39 | 0 | 8 | 0 | 0 |
| two lines | 76 | 60 | 0 | 60 | 0 |

Every pixel still off by more than 3 levels is one of the first two kinds. In 24 older icons with strokes, 72 images, nothing is worse, and
the ones with upright strokes go from 38 to 57 wrong pixels in Tintable to 3 to 9.

**On untouched icons the rule holds.** The other 24 icons are seeds 28828 (white on black) and 38839 (random colours), 832 strokes. The code was frozen at c556a748 and
the hashes of our 72 images pushed ([icon-strokes/check-drawn.tsv](icon-strokes/check-drawn.tsv)) before Xcode's were opened, once. Same means every pixel about the
stroke in Any, Dark and Tintable:

| strokes of the 24 untouched icons | | same before | off by more than 3 levels before | same now | off by more than 3 now |
|---|---|---|---|---|---|
| `<rect>`, whole or half pixels | 93 | 10 | 83 | 93 | 0 |
| `<rect>`, other fractions | 33 | 0 | 33 | 7 | 0 |
| `<rect>`, square | 4 | 1 | 2 | 1 | 2 |
| path or polygon, whole pixels | 47 | 10 | 37 | 43 | 0 |
| path or polygon, half pixels | 44 | 9 | 35 | 20 | 22 |
| path or polygon, other fractions | 26 | 0 | 26 | 2 | 0 |
| line, whole pixels | 146 | 96 | 50 | 143 | 3 |
| line, half pixels | 150 | 98 | 52 | 132 | 16 |
| line, other fractions | 100 | 14 | 23 | 25 | 0 |
| line, turned | 64 | 0 | 13 | 0 | 0 |
| two lines | 125 | 102 | 1 | 102 | 1 |

Beside these strokes 89 pixels are still off by more than 3 levels: 80 are corners in the middle of a pixel, 8 are corners of three lines on whole pixels (from 88 to 168, 10 wide; from 84 to 129, 22 wide; from 95 to 138, 26 wide),
all with their warning, and one has none (below). With the filled squares below that is 105, where it was 1,215;
44 are further off than they were, corners in the middle of a pixel. No image is exact as a whole: each has a soft edge a level off somewhere.

*What no warning named*, all three as they were before this change and still to do:

- one pixel at a bevelled corner of a two-piece line, 13 levels;
- the four corners inside a **filled** `<rect>` on whole pixels, 42 levels. Xcode's are full. Five of the 48 icons can show it, four of them here, and ours are wrong in all five;
- a background, `srgb:0.66178,0.87974,0.21238`, whose blue is a level off in a sixth of the pixels: not a colour beside a step of the first table, but one whose
  product with the matrix comes out one place of single precision below a step of the second. No order of that product gives a number above it.

## A product beside a step (2026-12-30)

A fill's colour goes through two tables: its components in Display P3 through the first, those times the matrix through the second. The
warning for "a colour beside a step" looked at the first alone. The background `srgb:0.66178,0.87974,0.21238` of an untouched icon (seed 38839) showed
the second needs it too: its blue comes to 0.037582394 after the matrix, a place of single precision below 0.037582397, where the table's next
entry begins. Xcode's image has that next entry, a level higher in 182,210 pixels.

How far from a step that can happen was measured with 72 flat colours of our own (`icon-colours/product.py`, seed 38113; Xcode 27.2, macOS 27.0.1
26A434), 54 of them with one product within 4 parts of a step, a part being half a place of single precision of each of the product's three terms
together. 70 are Xcode's in every pixel. Two aren't, in green, by a level in 10,423 and 7,000 of their 17,956 pixels: `0.729,0.303,0.492`, 2.0
parts below a step, and `0.623,0.381,0.325`, 2.6 below. Drawn with the green a step higher both are Xcode's in every pixel. The background above is 0.6 below one.

The rule isn't known. Ruled out, against those 72, the background and the colours of the older seeds within 60 parts: the three terms in any
order, fused or not; any change of the green's three numbers up to 1e-7, added up exactly; two matrices in a row, by way of XYZ, from either the
textbook's primaries or the ones profiles hold. So every product within 4 parts of a step is named, with "by one or two levels", as the other
colours beside a step are. By calculation that is 176 more of 100,000 random colours in a fill, and none in the greys Tintable draws.
Beyond 4 parts nothing was drawn for this question; the colours of seeds 71503 and 90533 there are Xcode's.

## Filled rectangles: corners and sides (2026-12-30)

Measured on two sheets of 225 filled rectangles each, `<rect>`s and paths, white on black, on whole pixels and at fractions (`icon-strokes/rows.py`,
RF0 and RF1; Xcode 27.2, macOS 27.0.1 26A434). Three rules came out of Xcode's images:

- **On whole pixels a rectangle is crisp:** its corner pixels are full. Ours had 214 of 255 levels in those whose 2x2 block shows the outside.
- **With a side anywhere else it has the edge of a soft stroke** ("A stroke's corners"): the ramp is as wide as the distance changes over the
  2x2 block, and it is drawn a pixel further, so the pixel diagonally outside a corner shows faintly (11 to 40 levels). Ours was empty there.
- **Its sides go to the nearest 256th of a pixel.** The sheets were drawn 36 times with the distance moved by 0.0005 at a time, and for each of 763
  sides at a fraction the moves noted that give Xcode's pixels all along it. Every side has some; none is needed for 692. The side at 0.341 has to
  move down and the one at 0.342 up, as the nearest 256th does. With that 760 come out (1/128: 668, 1/250: 625, 1/512: 707, always down: 662). It is what a graphics
  processor does with the corners of what it draws. Ours are the corners of the rectangle and a pixel around it; what lies between moves in proportion.

| 450 rectangles of the learning sheets | the same in every pixel, Tintable | pixels off | by more than 3 levels |
|---|---|---|---|
| before | 160 | 2,426 | 395 |
| corners | 367 | 2,020 | 7 |
| corners and 256ths | 444 | 47 | 6 |

Not settled, each with a warning: a corner in the very middle of a pixel, where the edge has no width and the last place decides (2 of the 6 pixels);
a side a few thousandths past a whole pixel (Xcode draws 696 to 722.004 as if on whole pixels: the other 4; how far past still counts as whole wasn't measured); a side that isn't on whole pixels, along which a few pixels
are off by a level, more of them in Any and Dark than in Tintable (one side is off along its whole length, by up to 2). And one not measured: a stroke or filled rectangle cut where its layer's canvas ends inside the icon.
The cut's own edge keeps the ramp it was measured with.

In 99 older icons with a rectangle, 297 images, none is worse; 1,064,489 pixels off before, 1,064,321 with the corners, and two more images exact.

**On untouched sheets the rules hold.** Two more sheets of 225 rectangles (seeds 61207 and 74453, `rows.py`), opened once after the code (f47112a8) and
the hashes of our images ([icon-strokes/fills-drawn.tsv](icon-strokes/fills-drawn.tsv)) were pushed:

| 450 untouched rectangles, Tintable | the same in every pixel | pixels off | by more than 3 levels |
|---|---|---|---|
| before | 171 | 2,831 | 388 |
| now | 442 | 35 | 5 |

The five are named by the warnings: three corners in the middle of a pixel and two of a rectangle with a side at 697.001. In Any and Dark together 261 pixels are off, where
7,961 were; all lie on a rectangle's soft edge, and but for the same five they are a level off, one 4. They showed that the frozen warning was too narrow: it left out sides on
256ths, 67 of whose 498 images over all four sheets have a pixel a level off. It names every side that isn't on a whole pixel now; none of the 1,140 images
of rectangles on whole pixels has a pixel off.

## Strokes on 256ths, and the seams of a corner (2026-12-30)

A sheet of 225 lines of two upright pieces, bevelled or mitred (`icon-strokes/rows.py`, RB0), showed three things. The first was measured as for filled
rectangles above, with the sheet drawn at 21 distances 0.0005 apart, for 1,050 sides and ends at fractions:

- **Each piece of a line is drawn through a quad of its own, whose corners go to the nearest 256th of a pixel.** It reaches half the pen and a pixel further than
  the piece on every side, past its ends too. That gives 1,049 of the 1,050; one quad about the whole line 1,017 at best (its inner sides then come out
  wrong), quads that end with the piece 1,031, none at all 943.
- **The corner between two pieces goes on from their sides**, each where its piece's quad has it.
- **A pixel whose centre is right on the seam between a piece and the corner is one or the other's, not both's.** It is the corner's where the seam is the corner's
  left or top side, else the piece's: 29 of 29, as graphics processors share out such pixels. Ours gave all of them to the piece; that was the pixel
  of the untouched icon above, 13 levels off without a warning.

An upright rectangle's stroke is drawn through one quad about its outside.

| | the same in every pixel | pixels off, Tintable | by more than 3 levels |
|---|---|---|---|
| RB0, 225 lines: before | 136 | 2,257 | 18 |
| now | 209 | 241 | 0 |

In 40 older icons with strokes, 120 images, none is worse: 230,393 pixels off before, 203,413 now, 182,210 of them one icon's background.
What is left is most of all slanted lines, whose quads aren't snapped here: how their corners' places spread over them wasn't measured. Along the soft edges of the others
a few pixels are off by up to 3 levels, more of them in Any and Dark, on half pixels too; the warning names every side that isn't on whole pixels now.

**On untouched sheets the rules hold.** Two more sheets of 225 bent lines (seeds 61207 and 74453), opened once after the code and the hashes of our images
([icon-strokes/bends-drawn.tsv](icon-strokes/bends-drawn.tsv)) were pushed. Before is with the filled rectangles' rules:

| 450 untouched bent lines | before | now |
|---|---|---|
| the same in every pixel, Tintable | 273 | 432 |
| pixels off, Tintable | 4,635 | 237 |
| of those by more than 3 levels | 23 | 0 |
| pixels off, Any and Dark together | 14,533 | 1,411 |

The largest difference is 3 levels, once. Every line that has one is named by the warning about edges.

## Lines on whole pixels with a soft edge (2026-12-30)

"A stroke's corners" left open why a few lines whose sides all lie on whole pixels have a soft edge all the same. Ten sheets of 185 lines (`icon-strokes/rows.py`,
R0 to R9: every length from one place, one length from every place, both axes, both ways, two pens; 1,795 lines, 251 of them soft) gave the answer:

- It is the line as a whole: where one end is soft, the other is. Pen and axis don't matter, the way it is drawn does.
- 67 long, every line that ends at 128 or before is soft and none that ends further on. A last place in single precision is worth twice as much from 128 on: the end is **worked
  out short by less than that**.
- For each of the 318 lengths the direction (length times one over the length) was given every error of a few last places. "Soft where the end comes out short of its pixel"
  leaves at least one for every length; "past it" leaves none for 17, "off it" none for 22.
- **Which error a length has** was compared with 19 ways to divide by it. One gives all of them: one over the length from an ARM processor's estimate (`FRECPE`, as the
  architecture's manual defines it) and two of its refining steps (`FRECPS`). The next best is wrong for 21 of 169 lengths, counting twice another as one. The end is the start and the length times
  that, rounded once.
- **Places count from the corner of the layer's image.** The sheets couldn't show that, all of theirs being next to 0. In the older icons the three soft lines that were left
  come out that way (corners at 64, 73 and 63) and not from the canvas's. The third has square ends, which are worked out from the same direction. Of 324 older lines
  none is wrong; seven more would be soft where their corner pixels can't show it.

| | pixels off | by more than 3 levels | images the same |
|---|---|---|---|
| R0 to R9, 30 images: before | 1,506 | 1,501 | 0 |
| now | 22 | 0 | 20 |

What is left is a level, once two, in the corner pixels of soft lines, with a warning. Lines of more than one segment, in a scaled layer or in a group of several keep the
warning of up to 42 levels: they weren't measured.

Our images of two kept sheets of 185 more lines each (seeds 61207 and 74453), 64 of which the rule makes soft, are in
[icon-strokes/lines-drawn.tsv](icon-strokes/lines-drawn.tsv) by their hashes, pushed before Xcode's were looked at.

**On the untouched sheets the rule holds** (opened once at be57d862): Xcode draws the same 64 of the 370 lines soft and the other 306 crisp.

| 370 untouched lines on whole pixels | before | now |
|---|---|---|
| the same in every pixel, Tintable | 306 | 370 |
| Any | 306 | 366 |
| Dark | 306 | 367 |
| pixels off, all six images | 372 | 7 |
| of those by more than 3 levels | 370 | 0 |

The seven are a level off, in corners the warning names. The 40 older icons with strokes, 120 images, have 36 pixels fewer that are more than 3 levels off, and none is worse.

## Slanted lines on 256ths (2026-12-30)

"Strokes on 256ths" left slanted lines out. In the older icons, all opened before, 103 slanted lines of one segment had 129,162 pixels along their edges, 3,151 of them off in Tintable by up to
3 levels. The same rule takes most of that away:

- **The line's quad is turned with it, and each of its four corners goes to the nearest 256th of a pixel.** It reaches half the pen and a pixel across, and a pixel past the end as drawn: a flat
  end's, or a square one's. In between a point is moved as the corners of its triangle are.
- An upright box about the line does nothing for it. A quad half a pixel, one and a half or two past the line, one that goes past a flat end by half the pen, and steps of 1/16, 1/128 or 1/512 are all worse than
  this one, and on none of the 60 white lines looked at is this one worse than none.
- Which way the quad is halved makes no difference to any pixel of the six icons drawn both ways.

The 40 older icons with strokes, 120 images: 203,377 pixels off before, 188,828 now, none worse; 182,210 are one icon's background. Of the 103 lines nine are the same in all three images, the others mostly
have a few single pixels a level off. A handful have about a hundred: three have a corner within 0.007 of the middle between two 256ths, and one (from 380, 388 to 424, 454, 32 wide with square ends) is
too low by a step on all four sides, for no reason found.

This is a fit to opened sets. Lines of several slanted segments are drawn as before. Sheets of both, and of what else is open (circles, ellipses and rounded rectangles at fractions, shapes a scaled
layer's canvas cuts, rectangles next to whole pixels, whole-pixel lines in scaled layers and in groups of two), come from `icon-strokes/more.py`: seeds 5309 and 5310 to learn from, 88171 and 90417 kept.
Icons whose layers have a plain fill of their own come from `icon-strokes/filled.py`: seed 5309 to learn from, 88171 and 90417 kept.
[icon-strokes/more.tsv](icon-strokes/more.tsv) has the hash of each, pushed before Xcode draws them.

## The rest of the shapes (2026-12-30)

Read from Xcode's images of the 18 learning icons above, of six more with shapes that pass whole pixels by a hair (`icon-strokes/hairs.py`, seed 6411), and of the 78 documents of the survey.
Pixels of all their images more than 3 levels off: 46,968 before, 88 now, and no icon has more pixels off than before. In the order they were found:

**Where a layer's image starts.** A gradient's noise is read from the image's corner, so an image that starts a pixel off has another noise in every pixel. The bounds of a path with curves are the
curves' own extremes, worked out in double precision and rounded to single; then they go out to whole pixels. A curve 1.39e-5 past x = 236 starts the image at 235; one 2.97e-5 past 570 ends it
at 570, as single precision has no such number there. All 24 layers of `hairs.py` agree. A path of straight lines keeps the corners it had. (Three documents had about 280,000 pixels off by it, and
have about 1,000.)

**Strokes.**

- An ellipse's stroke is a line along its curve, as a path's is; only a circle's is a distance from the ellipse. The number of chords was right already: 58 of 58.
- A rounded rectangle's stroke has one curve to a corner. The parser we read SVGs with writes some corners as two.
- The chords of a curve join round, however far they turn. Only a path's own corners are bevelled or mitred.
- Each segment covers its own strip, and a flat end cuts its own segment only.
- A bevel paints the parallelogram that the two sides' normals span, half the pen and half a pixel long (none of about 2,145 pixels against it); a mitre paints a kite to a pixel past its tip (one
  against it). A mitre's ramp goes a pixel past the shape's bounds.

**Round fills.** An ellipse's or a rounded rectangle's ramp also goes a pixel past its bounds, where the distances of a 2x2 block change by more than a pixel's worth: 13 levels above an ellipse of
5 by 19. A rounded rectangle alone in a layer with a fill of its own isn't multiplied by its bounds in the layer's image, and is in its shadow's.

**Paths whose rings cross.** Each ring adds its area in a pixel, with the sign of its direction; the sum, without its sign, counts up to the whole pixel (non-zero) or is folded back there (even-odd). We
went by each ring's first point and left the ring out if that was inside another. The sum isn't the area of the union: where a side covers 0.305 of a pixel and one across it 0.311, Xcode has 161 of 255
levels over a paint of 10, which is 0.616; the union would give 137.

**Which pixels of a large path are measured.** The rule was known: those whose centre's row or column an edge crosses, the others full or empty. The edge is taken **with its ends on 256ths of a pixel**, as a
quad's corners are. In four places looked at, the crossing lies 0.00007 to 0.0008 from the pixel's side, and that is what moves it across. Of the 78 documents 21 are better by it and none is worse.
Counting in every pixel whose diamond an edge clips changes nothing.

**Rectangles next to whole pixels.** One is crisp if none of its sides is more than 0.004 past a whole pixel, and none is short of one, even by 0.001. Of 225 rectangles 201 look different drawn crisp and soft, and
all 201 follow this. 0.005 is too far; what is between wasn't measured, and is warned of.

**Scaled layers.** Our raster of a scaled layer starts a pixel before its bounds, as its place on the canvas asks for. The 2x2 blocks that edges are smoothed over are counted from the bounds all the same, and
the extra pixel stays empty. That was the cause of nearly everything off where a scaled layer's canvas cuts its shapes (1,931 pixels more than 3 levels off, now 6), and at the corners of whole-pixel lines in scaled layers (47,
now none), once two more things were as Xcode has them: a rectangle that the canvas cuts is drawn whole and multiplied by the canvas, and a line's end falls short by its place in the canvas's pixels, not in the
layer's own.

- A layer in a fill of its own is drawn through the rectangle of its bounds, which already ends where the canvas cuts it: for a lone shape the canvas's edge counts once. This rests on one document. In 176 pixels of a column its path
  covers 0.9 and the canvas 0.8 of the pixel, 0.896 by the edge's ramp, and Xcode has 0.806 of the paint, their product. (We had 0.896 twice; a first guess, that the canvas doesn't cut there at
  all, gave 0.875.)

- With several shapes in a fill of its own the canvas's edge counts twice, once in the image of the shapes and once more at the fill's end: where it covers 0.6 of a pixel Xcode has 107 of 255, 0.647
  squared. The 2x2 blocks of that image are counted from its own corner. (`icon-strokes/paths.py`, seed 62418, sheet U2: 1,771 pixels more than 3 levels off before, 6 now.)

**Every piece has a quad of its own**, whose corners go to the nearest 256th of a pixel, and what is drawn moves with them. Upright rectangles and lines were known to be drawn so. Read from the 16 learning
sheets of `icon-strokes/paths.py` and `moved.py` (seeds 62418 and 33751) and the older ones. To tell one quad from another we worked back from Xcode's levels how far each piece's edge lies from where it
should, and compared that with how far the corners of a quad would have moved it: a right quad stands out from thousands of wrong ones at once (correlation 0.4 to 0.7 against 0.1).

- *An ellipse or a rounded rectangle*, filled: the rounded rectangle's quad reaches a pixel past its bounds, the ellipse's w / max(w, h) pixels across and h / max(w, h) down. Only pixels whose centre lies
  inside the quad are painted, those on its left and top sides included. Of 267 rows and columns whose centre is less than half a pixel past an ellipse the seven empty ones lie outside it, one row by a
  tie: at (17, 4.25) the row above is painted and the one below isn't.
- *A slanted segment of a stroke of several*: half a pixel wider than the pen on each side. Past a free end it goes half the pen less half a pixel (flat) or half the pen and half a pixel (square). At a
  pointed or bevelled joint it ends at the joint. At a round joint and between the chords of a curve it ends half a pixel past the line that halves the angle, each side for itself; where the line turns by 90 degrees or
  more it goes half the pen and half a pixel past the joint instead.
- The quad is halved from its first corner to its third, and each half moves by its own three corners. The other diagonal has four times as many pixels off.
- A stroked circle's ramp is worked out in halves, as the others' are.

Pixels off by a level or more on the sheets of joined strokes: 33,763 before, 2,514 now; on those of curved ones 14,449 and 2,521.

The rest was read from six more learning icons with 114 layers of thin strokes and shapes, in layers scaled by 0.25 to 2 and some of them more one way than the other (`icon-strokes/thin.py`, seed 19634, sheets T0
to T5).

**Thin strokes.** A straight line of less than 2.5 pixels is drawn another way, whatever its layer's scale. Its two sides each go up straight, not eased, over as much as the distance changes one pixel across and one down
together, and so do its two ends; the line covers the sum of its sides less one, times that of its ends. A round end is a square one there. The canvas cuts such a line at whole pixels.

- *Of 2.5 pixels exactly* it is drawn one way or the other, line by line. The rule used here at first, the length of the line's direction from its scaled points, was wrong for 6 of 52 and, on the untouched icons below, for 32 of 133;
  "Layers that share a sheet" ends with the one that gives them all.
- *A pen under a pixel* is drawn a pixel wide and that much fainter, for lines, circles and ellipses alike. An upright line that then lies on whole pixels is full.
- *The joints* of a pen of half a pixel or less are round, whatever the document asks for.

**The ends of a line of several segments, or a curve, or a dash.**

- An end piece of no more than a pixel is cut a pixel further out; a dash of no more than two pixels is so at its far end (2 is, 2.0005 isn't).
- A curve's own flat end is square to the way the curve goes there and not to its last chord, so it narrows the pen on one side. Where that is by more than 0.009 of a pixel (0.0086 isn't, 0.0104 is) the last chord is
  whole up to where the narrowing starts, and only the piece beyond has the slanted end's ramp: 110 of 113 pixels at 90 ends.

**Rectangles.** A `<rect>`'s stroke is four lines joined, whether its corners are round or not. That of a square is the shape itself, as a circle's is, round corners or not. A path of the same four sides was measured only as before.

**Layers scaled more one way than the other**, or as good as: where width by layer width and height by layer height differ in the last digits of single precision every line has a ramp a pixel wide, thin ones too, and a circle or a square is drawn
along its line, not as a shape.

**Where several shapes in a fill of their own start.** At first the 2x2 blocks of their image were counted from the box about the shapes, which is right for a layer that is alone. "Layers that share a sheet" below has the rule
for all of them.

**Thin filled shapes.** A rounded rectangle less than 2.5 pixels wide or high has square corners: of 135, 120 are Xcode's to a level with those only, 5 either way, 10 neither way, and none with round ones only.

Each of these switched off alone, in pixels off on all 38 sheets opened so far (by any level, more than one, more than three):

| | any | over 1 | over 3 |
|---|---|---|---|
| all rules | 54,346 | 8,048 | 2,216 |
| slanted curve ends cut the whole chord | 55,120 | 8,926 | 3,009 |
| an image in a fill of its own starts at the outlines' bounds | 60,778 | 13,547 | 6,052 |
| a square's stroke is four lines | 130,904 | 83,621 | 70,705 |
| unevenly scaled layers as the others | 65,410 | 18,737 | 12,143 |
| no line of just 2.5 pixels is thin | 55,491 | 9,100 | 3,227 |
| thin lines drawn as wide ones | 245,309 | 197,457 | 180,922 |
| pens under a pixel as they are | 158,482 | 111,307 | 95,444 |
| short end pieces cut where they end | 56,038 | 10,305 | 4,480 |
| joints of half a pixel as asked for | 54,965 | 8,290 | 2,445 |
| circles and squares as shapes in uneven layers too | 59,657 | 13,142 | 6,856 |
| segments not cut by their quads | 67,963 | 19,552 | 11,493 |
| faint lines on whole pixels stay faint | 54,520 | 8,222 | 2,390 |
| thin rounded rectangles stay round | 56,260 | 10,445 | 4,271 |

One shape for each way of drawing, 114 in all, is kept with Xcode's own levels in `actool/data/layer_shapes.txt`, and a unit test draws them.

**The distance field and the outlines** are worked out faster: the edges near a block of 16x16 texels are looked for once, and shapes and edges whose bounds are apart aren't compared. Drawn with main and with main and this alone, the 76
catalogs of the 78 documents that have an image are the same byte for byte, and so are all their messages.

### Seventy-four more icons, untouched

Listed before Xcode drew them and sealed until the rules above were frozen; the hashes of our own images (`icon-strokes/rest-drawn.tsv`) were pushed before they were opened. Then each was compared once.

| sheets | icons | shapes | off by more than 1 level | by more than 3 | pixels over 3 |
|---|---|---|---|---|---|
| strokes, fills, paths, moved and cut layers (`more.py`, `hairs.py`, `paths.py`, `moved.py`; seeds 88171, 90417, 71903, 75093, 18846, 90562, 24817) | 62 | 6,544 | 208 | 39 | 200 |
| thin strokes and shapes, uneven layers (`thin.py`; seeds 52801, 33297) | 12 | 12,288 | 855 | 473 | 3,785 |

No icon is Xcode's in every pixel; 2 of the 222 images are. All three images of the 62 icons together have 289,149 pixels more than 3 levels off as they were drawn before this section's rules, and 642 now; 1,052,528 and 42,856
off at all. Of the 78 documents of the survey 22 change: 1,915,401 pixels off in those images before, 42,079 now, no image with more than before and none with a larger difference.

What they contradict:

- **Where the 2x2 blocks of several shapes in a fill of their own start.** 253 of the 473 shapes and two thirds of the pixels are in the 32 layers of that kind on the sheets of thin strokes. Where the start is wrong every soft
  edge of the layer is off, by up to 106 levels.
- **Lines of just 2.5 pixels**, 32 of 133, by up to 111 levels.
- **Lines on whole pixels**: 2 of 414 have the other kind of end, 40 levels off in the pixels at their corners.
- **A canvas that cuts a layer's shapes**: in one layer of 6 without a fill of its own ten shapes are off along their edges, by up to 54 levels.

The rules stay as they were frozen. Only the warnings changed afterwards: they cover these cases and state the largest difference seen. A change to a rule needs new icons.

### Left

Of the 10,465 shapes on the 38 learning sheets 153 are still more than 3 levels off:

- A curve's ends, 64 of 457 curved strokes: single pixels, by up to 254 levels, mostly where the curve bends sharply in its last pixel or the pen is under a pixel wide.
- Slanted lines of just 2.5 pixels, 6 of 69, as above.
- Circles, ellipses and rounded rectangles stroked with a pen under a pixel or in an unevenly scaled layer: 45 of 933, by up to 41 levels.
- Dashes, 4 of 417, by up to 41 levels, and the strokes of rectangles, 2 of 252, by up to 27.
- Joints: 15 of 1,024 strokes, one or two pixels each, by up to 84 levels; a bevel's inner side where the line turns by less than 50 degrees, and a mitre's tip.
- A corner in the very middle of a pixel can be full or empty: two rectangles, 255 levels in one pixel each.
- Filled shapes no more than 2.5 pixels wide, 2 of them, by up to 71 levels, and a thin ellipse cut by its canvas, by 43.
- A canvas that cuts a rectangle, 2 of 47, by up to 21 levels, and one that cuts several shapes in a fill of their own, where the start of the 2x2 blocks is wrong on one of its two axes.
- Filled curved shapes: 3 of about 2,400, one or two pixels each, by up to 23 levels.
- Everywhere else an edge's pixels are a level off here and there, 3 to 5 of 1,000.

## The rims' two ends (2026-12-30)

A layer's two rims share a band, 12 pixels wide from 6 pixels inside its edge. In the 23 surveyed documents this actool draws in full (69 images of 1024) 43,388 pixels weren't Xcode's: 27,426 in the band and two thirds of
those at its two ends, where the light goes from none to all over a pixel or so.

**How it was measured.** Everything else about such a pixel is known, so the light the rim adds was changed step by step, 128 halves about ours, and those kept that give all three of Xcode's channels. That leaves one half or a
few per pixel, for 1,464,459 pixels of the documents. The orders of steps below were tried on those. The rule that came out was then counted on 577,568 pixels of 12 icons of our own, from Xcode's images we had already and that
no step was chosen on.

**The rule.** With `t` the depth in the band, `s` its step and `h` rounding to a half:

    t     = h(depth - start)                              depth = the distance field's red, less 0.5, times 409.6, in single precision
    s     = h(h|t(right) - t| + h|t(below) - t|)          right and below: the other texels of the pixel's 2x2 block
    slope = h(h(1.2) / s)
    inner = h(clamp(0.5 + h(t slope)))
    outer = h(clamp(0.5 + h(h(width - t) slope)))
    fall  = h(h(1 - h(decay)) + h(decay) h(1 - clamp(h(t / width))))
    rim   = h(h(h(inner outer) h(fall angle)) h(strength))

Before, only the fall was worked out from `t`; the ends and their step were from the depth in single precision.

**What the numbers rule out.** Wrong pixels of the 12 icons, with one step changed at a time. "In" is less than 0.8 pixels into the band, "out" more than 11.2:

| | first rim: in | between | out | second rim: in | between | out | all |
|---|---|---|---|---|---|---|---|
| pixels | 35,429 | 249,970 | 34,687 | 27,518 | 200,612 | 29,260 | 577,476 |
| **the rule** | 148 | 903 | 110 | 9 | 53 | 9 | **1,232** |
| the depth isn't rounded | 141 | 2,229 | 5,145 | 6 | 392 | 5,552 | 13,465 |
| the ends are eased, 3x² - 2x³ | 20,472 | 903 | 19,330 | 15,370 | 53 | 15,217 | 71,345 |
| the fall's own two steps aren't rounded | 267 | 2,176 | 201 | 64 | 341 | 16 | 3,065 |
| the fall's product is rounded before its sum | 148 | 1,657 | 110 | 9 | 369 | 9 | 2,302 |
| the ends by the fall first, then the angle | 207 | 903 | 133 | 172 | 53 | 7 | 1,475 |
| the strength by the angle and fall, then the ends | 255 | 903 | 113 | 12 | 53 | 13 | 1,349 |
| the strength first | 450 | 3,059 | 159 | 40 | 645 | 34 | 4,387 |
| the strength by the angle first | 453 | 2,847 | 177 | 39 | 702 | 35 | 4,253 |
| the angle is rounded | 346 | 1,762 | 144 | 33 | 486 | 34 | 2,805 |
| the depth by the slope isn't rounded | 177 | 903 | 102 | 172 | 53 | 9 | 1,416 |
| only the sum is rounded | 417 | 3,398 | 220 | 248 | 911 | 63 | 5,257 |

And on the documents' pixels, 5,924 of 1,464,459 wrong with the rule: 21,835 with the step taken from depths rounded before the start is subtracted.

- **It depends on** the depth, its step within the 2x2 block and, through the angle, the edge's direction; the two rims differ in the angle's cut and the strength alone.
- **It doesn't depend on** the icon's appearance or which side of the shape it is on: the same rule holds in Any, Dark and Tintable, and the wrong pixels that are left have no side.
- **Not told apart**: whether 1.2, the slope and the two ends are rounded (1,240, 1,226 and 1,232 wrong without it). Of the documents' pixels 6,127 are wrong without the first, 5,924 with it.
- **Not measured**: other sizes. Both sets are 1024 images of iOS; macOS's smaller ones use the same steps.

**A lower layer beside an upper one.** Where a texel's neighbour in the block belongs to a layer above, its step is its own shape's, as if the layer above weren't there. Without that the ends of lower layers were worse than before
in groups whose layers overlap. The field keeps that step in its alpha.

**What it changes.** Wrong pixels in the 23 documents: 43,388 before, 26,799 now, and 3,475 and 2,419 by more than a level. Of
the survey's 78 documents 21 change, none for the worse. Of 709 images of 240 random glass icons of our own, all compared before for other rules, 631 come closer, 77 stay as they were and one has 5 more pixels off, of 84,264.
None of these is an untouched set.

**Untouched.** 24 random glass icons (seed 60917), listed before Xcode drew them; the rule was frozen and the hashes of our images pushed (`icon-strokes/rims-drawn.tsv`) before they were opened, once. Of their 72 images 57 come
closer, 15 stay as they were and none gets worse: 122,189 wrong pixels before, 116,107 now; by more than a level 26,502 and 26,293, by more than three 8,532 and 8,534. Three images are Xcode's in every pixel, as before. What is
left in them is mostly not the rims'. (macOS 27.0.1 26A434 on an M5 Ultra, virtual; Xcode 27.2 27B52.)

**What is left in the band** isn't the rim's: of the 903 pixels of the first rim between the ends, 736 are Xcode's if they take the direction of a texel no more than two away: another point of the edge is about as
near there, and Xcode's field has that one. Why isn't known; an edge's pixels are a level off here and there, which moves its points. The second rim, which hardly depends on the direction, has 53.

## Layers that share a sheet (2026-12-31)

A layer with a fill of its own and several shapes is drawn as an image first, and its edges are smoothed over 2x2 blocks of that image's texels. Counted from the image's own corner the blocks were wrong for half of such layers in
groups with more than one, and then every soft edge of the layer is off, by up to 106 levels.

**How it was measured.** An icon of ours has 64 layers, each with a few marks in a cell of its own and two dots far out in the corners of a box, so that the box alone changes. It is drawn with each of the four ways the blocks can lie on
two axes; in every cell one of them is Xcode's to within a few pixels and the other three are off by 100 or more. That gives two bits a layer. 12 sheets of random strokes came first (`icon-strokes/blocks.py`; 765 of 768 layers can be
told), then, as those alone didn't give the rule, 20 sheets of boxes with one thing varied at a time (`packs.py`), then ten with wide boxes among narrow ones (`mixed.py`). The lists were pushed before Xcode drew them.
(macOS 27.0.1 26A434 on an M5 Ultra, virtual; Xcode 27.2 27B52.)

**The rule.** The images lie side by side on sheets of 1024 x 1024 texels, and the blocks are the sheet's. If a layer's image has its left side at L on the canvas and at X on the sheet, the blocks start at odd L + X, and the same downwards.

- *Who shares.* The layers of one group that have a fill of their own and more than one shape. One with a single shape or in its SVG's colours takes no place, and another group has sheets of its own.
- *Size.* The box about the layer's shapes in whole pixels, its far sides first cut down to 256ths (739.00007 ends at 739, 739.004 at 740). A stroke counts as far as it is drawn, a dashed one as if it had no dashes; a curved one
  half a pen further than the curve on every side, at flat ends too; a corner whose point is cut off half a pen about it. A shape without paint or opacity counts, one that lies wholly off the icon doesn't.
- *Room.* Two texels are left free to the right of each image and below it, and count in every limit.
- *Order.* Images wider than half a sheet come first, one under another in the order their layers are listed. The rest go by height, the highest first, equal ones as listed.
- *Rows.* The first row of those goes across the whole sheet, under the wide ones, or on a new sheet if its first image has no room there. After it rows are half a sheet wide, each in the half that ends higher, the left one if both end
  alike. What doesn't fit starts a new sheet, and earlier ones aren't gone back to.
- *Too large.* An image with less than two texels to spare in 1024 isn't on the sheet: 1,022 fit, 1,023 don't. Its blocks start where they do for a layer that is alone.

All 765 layers of the 12 sheets, the 20 sheets' and the ten sheets' 367 come out. On the ten, whose sizes and order were chosen to tell such rules apart, with one thing changed at a time (layers of 367 that start elsewhere):

| | wrong |
|---|---|
| the rule | 0 |
| the wide ones last | 154 |
| the wide ones on sheets of their own | 146 |
| the wide ones by height | 4 |
| no row across | 80 |
| a row across only at the top of a sheet | 57 |
| a row across only on the first sheet | 6 |
| equal heights the other way round | 160 |
| always the left half | 156 |
| no room to the right | 72 |
| no room below | 26 |
| the room not counted in the sheet's size | 16 |
| halves of 511, of 514 | 141, 31 |
| shapes off the icon count | 30 |

The sizes were tried in the same way on the 12 sheets: without any one of the statements about strokes some layers there start elsewhere.

**Two things the ten sheets showed besides.** In a layer with a fill of its own a stroke painted with a gradient is drawn as any other stroke, not as its outline's fill (9 layers, 58 pixels each more than 3 levels off before, 9 now). And the
box whose own soft edge the image is drawn through is that of the shapes on the icon, without those that lie wholly off it.

**Not measured here**: a shape that the icon's edge or a clip path cuts through, in such a layer. Later sheets had both ("Opacity, and glass on some layers only"): the edge makes no difference, a clip path is warned of.

**Lines of just 2.5 pixels.** Which of them are drawn as thin was open, with 38 of 185 wrong. The 150 different ones of the sheets opened so far were drawn both ways: three lie under other shapes, and for each of the other 147 one of the
two is Xcode's to within a few levels in all its pixels together, or the other is far worse. 47 are thin, 41 of the 83 slanted ones and six upright ones, 4.8, 13, 22.5 and 26 units long. An upright line's direction has a length of just one
unless its reciprocal is estimated: with that of "Lines on whole pixels with a soft edge", the processor's estimate and two steps, it comes out a hair short for those lengths. The rule is

    d = b - a                                   from the coordinates as written, rounded to single precision after the subtraction
    u = d · reciprocal(sqrt(x² + y²))           single precision
    thin where |u| < 1                          not rounded

and gives all 147. With the coordinates rounded first 8 are wrong, with the points of the canvas 18, with a correctly rounded division 32 or more, by the quad's corners on 256ths 37, and drawn all wide 47. Curved, dashed and joined lines
aren't of this kind.

### Twenty-nine more icons, untouched

Listed and drawn before the plain sheets above and kept sealed; the rules were frozen and the hashes of our 87 images pushed (`icon-strokes/blocks-drawn.tsv`) before they were opened, once.

| sheets | icons | images closer, same, worse | pixels off before | now | by more than a level before | now |
|---|---|---|---|---|---|---|
| layers with a fill of their own in one group (`blocks.py`; seeds 13591, 64037) | 8 | 24, 0, 0 | 263,566 | 25,415 | 213,551 | 7,832 |
| thin strokes and shapes (`thin.py`; seeds 39089, 72253) | 12 | 24, 12, 0 | 96,434 | 75,686 | 40,711 | 23,009 |
| moved and scaled layers (`moved.py`; seed 72253) | 9 | 3, 24, 0 | 6,460 | 6,289 | 603 | 432 |

- **Layers that share a sheet**: none of the 512 layers of the first kind has more than two shapes off along their edges; before, 127 had most of theirs. Nor does any of the 32 scaled layers with a fill of their own, whose warning is
  gone.
- **Lines of just 2.5 pixels**: 108 of 108 (three more lie under others), 72 before. Their warning is left only for lines that aren't a `<path>`'s, whose numbers this actool has from usvg in single precision.
- **What they contradict**: one icon, seed 72253's T3, has 18,114 of the pixels that are off by more than a level. Its layers have no fill of their own, and the blocks of their common image start a pixel too low. The box about its strokes
  as above, a curve's half a pen further on every side, begins at 37 where the drawn bounds begin at 38, and with that corner 779 are left. On the 111 icons of ours with such layers the two corners are an odd number of pixels
  apart twice; the other one, seed 90417's J, looks the same with either. It isn't in the rule, as it was found on these icons; a warning says where the two differ, by up to 114 levels.
- Of the 2,772 shapes on the eight sheets of the first kind 102 have a pixel more than three levels off in the Any image, five circles on one of them the most, 49 to 111 each by up to 72 levels.

## Opacity, and glass on some layers only (2026-12-31)

The opacity of a layer and of a group, and groups with glass on some of their layers only, were drawn without any glass, a warning naming the setting: 13 of the 78 documents of the survey were drawn so in all their images for nothing else, and two in some.

**How it was measured.** 87 icons of our own (`icon-strokes/opacity.py`; `opacity.tsv` has each one's hash), listed and pushed before Xcode drew them once: 52 to learn from and 35, of other seeds, kept sealed. Four of the 52 are sheets of
cells with two overlapping rectangles on whole pixels in each, for the arithmetic; 31 are three shapes that stay as they are, with one or two settings changed in each; seven are for three things left open before (below), and ten
are random. (macOS 27.0.1 26A434 on an M5 Ultra, virtual; Xcode 27.2 27B52.)

**The rules.** Every product and sum is rounded to a half.

- *A layer's image.* A layer with a fill of its own, or with a single shape, has its paint's opacity times the layer's. Another's shapes are drawn over one another at full strength in an image of their own, and that is laid over the layers below,
  its colour and its alpha times the opacity: where two of its shapes overlap only the upper shows. Its 2x2 blocks stay the group's.
- *A layer's shadow.* Its tile is drawn and blurred at full strength, in 8 bits as ever, and takes the opacity as it is read back.
- *A layer of opacity 0* is no part of the group's image, which starts and ends without it (the noise of a gradient is read from there), but it is of the glass: it has its light and counts for the rows the body thins over.
- *A group.* Its shadow's strength, its image and its light are each taken times its opacity and laid over what is below in turn. The body's weight is multiplied first and rounded, then the texel by it. The icon's dark hairline shows through
  the image as far as it is transparent.
- *Glass on some layers only.* All layers are in one image, and all cast shadows. The light, the distance field, the body's rows and which layer is the lowest know only the layers with glass. The body thins the whole image where it is inside the
  glass, a layer without glass that lies there too; outside of it is opaque.

On the 52 icons, with one statement at a time left out or changed (pixels off by more than a level in all three images):

| | off | by more than a level | icons that change |
|---|---|---|---|
| main | 108,189,182 | 85,178,731 | |
| the rules | 163,953 | 22,141 | |
| each shape of a layer faded by itself | 609,262 | 390,576 | 7 |
| a layer with a fill of its own faded as an image | 213,509 | 25,223 | 8 |
| a single shape faded as an image | 169,555 | 22,459 | 15 |
| the shadow's tile faded before its blur | 642,817 | 39,641 | 19 |
| a layer of opacity 0 in the image | 264,839 | 25,616 | 1 |
| a group's shadow at full strength | 7,426,640 | 5,286,702 | 16 |
| a group's light at full strength | 5,227,380 | 3,487,112 | 15 |
| a group's texel times the weight, then the opacity | 210,682 | 23,876 | 4 |
| the hairline hidden by a group's image at full strength | 165,135 | 23,275 | 2 |
| layers without glass part of the glass | 4,361,804 | 3,619,692 | 19 |
| the body's rows those of all layers | 879,791 | 414,280 | 4 |

A layer's image with blocks of its own would change 7 pixels; the icons hardly tell. What is left is what icons without these settings have.

**What the 52 have.** 124 different opacities of layers between 0 and 1, and 0; 15 of groups; on layers with and without a fill of their own, of one shape and several, scaled ones, in groups of either lighting, with each kind of shadow, translucent and not; layers
without glass at the bottom, between and on top; both settings by appearance. One layer with a gradient as its fill has an opacity between 0 and 1, in one appearance only; nine have in the kept ones.

**Not measured**: a layer of an opacity whose SVG has a gradient or see-through paint that shows, a clipped layer with an opacity or beside layers with glass. These were drawn without glass as before, the reason named, until [the next section](#blend-modes-png-layers-blurred-groups-and-clip-paths-2026-12-31). None of the survey's documents
has the first.

**Three things left open before.**

- *Where the image of layers without a fill of their own starts.* The blocks start at the corner of the box about the shapes' outlines, as for images that share a sheet, not at that of what is drawn; the untouched icon of the last section had shown
  it. Six of the new sheets tell the two apart, two of them among the 52, and these go from 40,254 pixels off to 4,483. A stroke with a gradient is the fill of its outline in such a layer, and that outline's box counts: two older random icons, right before,
  showed it (42 and 9 pixels). Nothing is cut off at that corner unless the layer is scaled (one older sheet).
- *Lines of just 2.5 pixels that are a `<line>`*: as those of a `<path>`, from the differences of the numbers written. All 196 on a sheet come out, 82 of them thin.
- *Shapes that the icon's edge cuts* in a layer that shares a sheet: two sheets with 48 such layers have as few pixels off as others, 157 by more than a level, so what is cut off doesn't count for the size, or doesn't matter. Clip paths do: along
  the sides a clip path shares with the shape it cuts Xcode has twice what this actool draws, 64 of 255 levels and not 32. The three kept sheets of the first kind say the same, 234 pixels, and only
  clip paths are warned of now.

### Thirty-five more icons, untouched

The rules above were frozen and the hashes of our 105 images of them pushed (`icon-strokes/opacity-drawn.tsv`) before these were opened, once. No setting is changed singly in them; the 24 random ones have opacities, layers without glass or both in every one.

| | icons | closer, same, worse | pixels off before | now | by more than a level before | now |
|---|---|---|---|---|---|---|
| random (U) | 24 | 24, 0, 0 | 59,170,118 | 186,761 | 42,562,903 | 93,348 |
| where the image starts (C) | 6 | 4, 2, 0 | 94,401 | 13,890 | 59,697 | 1,281 |
| shapes the icon's edge cuts (E) | 3 | 0, 3, 0 | 2,238 | 2,238 | 234 | 234 |
| clip paths (K) | 1 | 0, 1, 0 | 5,433 | 5,433 | 4,861 | 4,861 |
| `<line>`s of just 2.5 pixels (N) | 1 | 1, 0, 0 | 22,608 | 994 | 21,575 | 63 |

- **What they contradict**: `U86311x15` in Dark, 78,180 of the pixels now off by more than a level. The icon's light layers take its fill in Dark, one of them in a group whose opacity is given for Dark. Ours says so in the catalog and draws it so,
  but Xcode *draws* it in its own colour, up to 73 levels from the other (**corrected on 2027-01-01**: and its catalog says the same; this note first had it that the catalog has the icon's fill, [which was read wrongly](#light-layers-in-dark-and-pictures-larger-than-the-icon-2027-01-01)). Drawn so, 458 pixels of its Dark image are left off, six of them by more than a level. No other of the 87 icons has such a layer and none of the survey's documents, so it wasn't in the rule but warned of; it is now ([below](#blend-modes-png-layers-blurred-groups-and-clip-paths-2026-12-31)).
- **Along scaled rectangles**: 718 of the 752 pixels of `U86311x16`'s Any image that are off by more than a level lie along the sides of one glass rectangle with round corners, scaled by 0.8, up to 30 levels off; in `U86311x21` 458 of 1,903 along one scaled by 0.93,
  up to 11 off. Both have sides that aren't on whole pixels. No rule yet; it isn't about opacity. The other 1,445 of the latter lie along its other shapes and have no known cause.
- **Clip paths**: the kept sheet is as the learned one, twice our level along shared sides. ([Explained now](#blend-modes-png-layers-blurred-groups-and-clip-paths-2026-12-31).)
- The catalogs' other data, 964 entries on these and 1,404 on the 52, are Xcode's, all of them.
- After they were opened only warnings, notes and tests changed: the new warning, and the one about shapes that the icon's edge cuts taken back. Our 105 images are the same ones.

### What is still far from Xcode in the survey, by size

Pixels off by more than a level in all images of the 78 documents of the survey: 101,328,359 before these rules, 71,161,024 now. Documents drawn with all their glass: 25 before, with 2,419 such pixels together; 38 now, with 7,459. The others by what they
have that isn't drawn yet:

| | documents | pixels off by more than a level |
|---|---|---|
| macOS icons | 16 | 20,977,653 |
| a blurred group (`blur-material`) | 7 | 15,389,883 |
| glass on a PNG layer | 7 | 14,572,856 |
| both of these | 3 | 6,781,320 |
| two or all of blur, PNG and a layer's `blend-mode` | 3 | 6,650,574 |
| a layer's `blend-mode` | 3 | 6,155,206 |
| a group's `blend-mode` | 1 | 626,073 |

## Blend modes, PNG layers, blurred groups and clip paths (2026-12-31)

What the survey's documents still had that was drawn without any glass: a layer's or a group's `blend-mode`, a PNG layer, a group's `blur-material`; and a clip path beside glass, and a faded layer whose SVG has a gradient or see-through paint, which the last
section left out because they weren't measured.

**How it was measured.** 174 icons of our own (`icon-strokes/material.py`; `material.tsv` has each one's hash), listed and pushed before Xcode drew them once: 122 to learn from and 52, of other seeds, kept sealed. Of the 122, 110 change one thing at a
time: 22 blend modes (B, eight of them sheets of 24 or 60 pairs of colours on whole pixels, for the arithmetic), 28 blurs (V), 24 PNG layers (P), 12 light layers in Dark (O), 6 faded paints (G), 9 clip paths (K), 9 scaled rectangles (S); 12 are random (U). One of them, `refractivity`
given as a plain number (V31), Xcode refuses. (macOS 27.0.1 26A434 on an M5 Ultra, virtual; Xcode 27.2 27B52.)

### Blend modes

- They are the ten Icon Composer offers, by the formulas CoreGraphics documents for them, on premultiplied colours, each step rounded to a half in the order `glass::blended` has. A layer's mode acts on what its own group has drawn so far, in the group's image; a group's on everything below it, after the
  body's weight and the group's opacity.
- *Plus darker and plus lighter aren't cut* at 0 and 1: the sum goes on into the filter, whose matrix takes what is past the end into the other channels.
- A layer with a mode is laid over the others as one image, like one with an opacity.
- A layer's mode acts in its shadow's tile as well.
- *Light layers in Dark.* A light layer takes the icon's fill in Dark unless it is given one, or an opacity, for Dark. It doesn't either when its *group's* opacity is given for Dark. This is the case the last section's untouched icon showed; twelve icons that change one setting at a time say that it is the opacity's being given that
  counts, not its value (1 for 1 does it as well), and that no other setting of the group does.

### PNG layers

- *Its edge* is where its alpha is a half. The field's mask is `clamp(0.5 + (alpha - 0.5) / step)`, the step what the alpha changes by to the two other pixels of its 2x2 block; the blocks start a pixel out of the image's corner. What the flood doesn't reach is as far from the edge as the field goes.
- *Where there are SVG layers above it* in a group that is lit as one, these are no part of the glass, from the lowest picture on. In a group whose layers are lit each by itself every layer has its field.
- *The field starts at the picture's own corner* where it is all of the glass, else at the group's.
- *A scaled picture* is read through a cubic (Catmull and Rom's), one at its size between two texels, by 256ths.
- *In its shadow's tile* it is halved, four texels to one, as often as brings it nearest to its size there, then read between two texels. The shadow of a picture alone in its group, without glass and not scaled, is 1,021 1,024ths of its size in Any and Dark. We know no reason for that; two icons have it.
- *Tintable* takes the luma of its premultiplied colour, green first, where a fill's is red first.
- An opaque picture doesn't hide the icon's hairline in Dark.

### Blurred groups

What is below the group, its own shadow on it, is blurred, and the blur is laid over it through the group's outline, whatever the layers' opacity. Then the group's image comes over that as ever.

- *How wide.* The Gaussian's sigma is 64 pixels times the setting, on a picture of 1,026 pixels, its edges repeated once. (In the pixel around the icon there is only the fill, and the edges repeated are those of the part that is blurred: see "How the image below a blurred group is copied smaller".)
- *How.* One pass is up to 5.25 texels wide, the shadow's own. For more, the picture is first drawn smaller, into texels sigma / 5.25 pixels apart, and drawn large again after. Both are read through the shadow's quadratic B-spline. A copy more than 8 times smaller is made in two steps, by the bound of our icons: 7.3 times was one step, 9.8 was two.
- *Through the outline*: `clamp(0.5 + d / step)` of the field's distance and what it changes by to the pixels of the block.
- *The picture has a margin of a pixel* in an icon with such a group, in that appearance: the fill's noise is a pixel further on, the canvas rims' too, and the light's 2x2 blocks begin a pixel later.

### Clip paths and faded paints

- *A clip path that is an upright rectangle* covers what a rectangle drawn by its distances covers, 0.844 of a pixel it has three quarters of, not its area. This is the "twice our level" of the last section. Other clip paths cover their area, as before.
- A clipped layer beside glass, or with glass or an opacity, is drawn as the others are. So is a faded layer whose SVG has a gradient or see-through paint: the shapes are put together and faded as one, if there are several, or the paint is.

### Seams

Where two shapes of a layer meet edge to edge, both cover part of the pixels between them, and a little stays open: 10% where one has 36% three times over and the other 61%. Our field took those pixels for an outline and lit it, along the whole seam. Xcode's
doesn't. **A partly covered pixel is on an outline only if the square of its Sobel gradient is over a half.** That is the test the field has always had for whole and bare pixels, over 15 there; a straight side has 16. A pixel that fails it keeps its cover, which the pixels beside it still see.

Eleven icons were tried: three documents of the survey, one of this section's own random ones (`U61507x03`), and seven of the 240 random icons of the earlier sections, which therefore count as learned from here. Pixels off by more than a level in three images (the bounds of 1 and 0.65 were tried only for pixels at least half covered):

| | no such rule | over 1 | over 0.65 | **over 0.5** | none less than half covered within two pixels |
|---|---|---|---|---|---|
| the document with a seam through all of it | 451,173 | 10,642 | 10,244 | 10,244 | 14,559 |
| the second | 13,872 | 12,426 | 12,340 | 12,329 | 12,945 |
| the third | 15,233 | 13,710 | 13,531 | 13,473 | 14,230 |
| `U11033x18` | 219 | 405 | 219 | 219 | 405 |
| `U11033x24` | 6,460 | 4,255 | 2,524 | 720 | 3,940 |
| `U11727x07` | 9,154 | 5,141 | 5,141 | 4,858 | 6,165 |
| `U4453x38` | 4,871 | 878 | 850 | 636 | 829 |
| `U61507x03` | 765 | 1,470 | 765 | 765 | 765 |
| `U88903x08` | 6,367 | 1,604 | 802 | 277 | 449 |
| `U88903x29` | 4,392 | 351 | 159 | 161 | 159 |
| `U92218x01` | 29,307 | 4,380 | 1,754 | 1,754 | 3,788 |

`U11033x18` has a single such pixel, at the end of a wedge between two shapes, with 0.706, and Xcode lights it. `U88903x29` has one with 0.468 where a sliver ends, and Xcode doesn't light that; a bound of 0.3 leaves it 739 pixels, and the document with the seam 37,208.
The last column was our first rule, a distance, which `U11033x18` showed to be wrong. Filling such a pixel instead of only passing it over is worse too: `U88903x08` keeps 585. None of our 184 older sheets has such a seam, and none of them changes. A few other documents lose a little,
none more than 428 pixels of 25,846, by this or by the blur's outline. It needs sheets of its own.

### What each rule does

Pixels off by more than a level in all three images of the icons named, with the rule and without it:

| the rule | icons | with it | without |
|---|---|---|---|
| a group's screen and overlay round once more than a layer's | B10, B11 | 0 | 868 |
| plus darker and lighter not cut | B00, B02, B12 | 2 | 79,905 |
| light layers in a group with an opacity for Dark keep their colour | O01, O09, O10 | 2,079 | 126,813 |
| a picture's edge at half its alpha | P00, P06, P12 | 2,974 | 154,982 |
| its blocks start a pixel out | P00, P10, P13 | 492 | 9,814 |
| the glass ends at the lowest picture, not the highest | U61507x09 | 611 | 95,581 |
| the glass ends at a picture | P16, P18 | 692 | 137,661 |
| the field starts at a lone picture's corner | U61507x09 | 611 | 5,951 |
| its grey adds green first | P03, P08 | 147 | 1,898 |
| a scaled one through a cubic | P13, P14 | 870 | 22,712 |
| halved for the shadow | P10, P12, P13 | 2,990 | 3,408 |
| the lone one's smaller shadow | P02, P07 | 281 | 2,808 |
| an opaque one leaves the hairline | P08 | 0 | 9,891 |
| the group's own shadow is blurred too | V01, V12, V22 | 10,925 | 2,349,523 |
| drawn smaller through the spline | V01, V03, V22 | 12,405 | 54,244 |
| drawn large again through the spline | V01, V03, V22 | 12,405 | 18,975 |
| smaller in two steps from 8 times | V00, V27 | 14,365 | 309,350 |
| through the outline by its step | V01, V26, V33 | 12,546 | 18,151 |
| the fill's noise a pixel on | V01, V04, V22 | 11,001 | 271,255 |
| the canvas rims' noise a pixel on | V01, V04 | 4,610 | 7,694 |
| the light's blocks a pixel on | V01, V22, V27 | 12,382 | 16,991 |
| an upright clip covers as a drawn rectangle | K00, K04, K05 | 59 | 4,667 |

A lower bound of a pixel for the step of the blur's outline was tried and is out: 14 icons are the same or a little better without it.

On the learned ones as a whole:

| | icons | pixels off, main | now | by more than a level, main | now |
|---|---|---|---|---|---|
| blend modes (B) | 22 | 52,149,732 | 50,890 | 38,583,464 | 7,300 |
| light layers in Dark (O) | 12 | 296,722 | 45,318 | 259,047 | 9,688 |
| PNG layers (P) | 24 | 53,180,943 | 90,748 | 43,526,854 | 10,356 |
| blurred groups (V) | 27 | 58,132,190 | 1,113,300 | 42,880,486 | 71,351 |
| faded paints (G) | 6 | 15,025,968 | 23,486 | 12,816,212 | 3,308 |
| clip paths (K) | 9 | 9,941,101 | 11,702 | 8,383,792 | 1,762 |
| scaled rectangles (S) | 9 | 4,510 | 4,510 | 401 | 401 |
| random (U) | 12 | 29,768,706 | 219,784 | 22,420,073 | 31,373 |
| all | 121 | 218,499,872 | 1,559,738 | 168,870,329 | 135,539 |

The 240 random icons of the earlier sections have none of the four settings. Without the seven that taught the seam rule, 688 of their images can be compared: 96 are closer than on main, 588 as far, and four further by five pixels at most; 3,649,154 pixels off are 3,519,934 now, and 1,883,331 by more than a level 1,857,026.

**The 52 kept icons.** The rules and the hashes of our images of them (`icon-strokes/material-drawn.tsv`, 8 bits a channel) were pushed before they were opened, once; no drawing has changed since. Three images each:

| | icons | pixels off, main | now | by more than a level, main | now |
|---|---|---|---|---|---|
| light layers in Dark (D) | 4 | 321,199 | 18,783 | 276,026 | 1,924 |
| faded paints (G) | 3 | 7,643,521 | 20,475 | 6,658,437 | 1,900 |
| clip paths (K) | 3 | 3,967 | 3,967 | 125 | 125 |
| groups with an opacity for Dark (O) | 3 | 61,407 | 8,537 | 46,461 | 1,877 |
| scaled rectangles (S) | 3 | 9,136 | 9,136 | 1,197 | 1,197 |
| random (U) | 36 | 78,154,017 | 669,394 | 55,767,209 | 85,000 |
| all | 52 | 86,193,247 | 730,292 | 62,749,455 | 92,023 |

109 of the 156 images are closer than on main, 47 the same, none further. None is Xcode's in every pixel. What they contradict, or show for the first time:

- `U94723x29`, 39,325 of the 92,023 pixels: a group with a blur of 1 that is laid on as plus lighter. Inside a triangle drawn as a line ours is up to 5 levels darker than Xcode's and along its sides lighter, as if Xcode's were spread further. `U94723x27`, multiply with a blur of 0.05, has 4,192. Each setting alone is right.
- `U94723x06`, 5,743: soft light on a group with glass, which no learned icon has; up to 17 levels. It wasn't warned of.
- `U94723x17` and `x18`, 3,645 and 3,670: the layer-colour shadow of pictures of which one is scaled, up to 6 and 23 levels, mostly in its blue.

After they were opened only warnings, notes and tests changed: soft light on glass has a warning, and the numbers in the others are the most that any image with that setting is off, of the 173 icons and the survey.


**What the 122 have.** Every mode on layers without glass five or six times, with glass one to seven (soft light on none), of groups once each and five of the nine with glass too; 11 values of the blur, in 26 pairs with a translucency; pictures of 512, 757, 1,024 and 2,048 pixels in nine scales, with and without glass, a fill of their
own (never a gradient), an opacity (two), a mode (three), in blurred groups (four) and in groups lit as one (four).

**Not measured, or not exact:**

- a group that blurs what is below it and has a blend mode of its own; soft light on a layer with glass, and in a group with glass (both above);
- *the layer-colour shadow of a group with a mode on one of its layers*: up to 25 levels off, in 10,464 pixels by more than three. Neither leaving the mode out there nor blending in sRGB does better;
- *the light along a scaled picture's edge*, and a picture 2,048 pixels wide: up to 73 levels, 2,655 pixels in all three images of the worst;
- *a line of light eight rows below the lowest shape* of a group whose layers are lit each by itself: 2 or 3 levels, on one row. Icons without any of these settings have it too;
- with a blur, a pixel along the icon's edge, by one level;
- the grey of a grey PNG's catalog entry, warned of already.

### What is still far from Xcode in the survey, by size (2026-12-31)

Pixels off by more than a level in all images of the 78 documents: 71,161,024 before these rules, 23,453,632 now. Documents drawn with all their glass: 38 before, 61 now; 59 of them can be compared, 355,638 such pixels together, 42 of them with less than a thousand each.

| | documents | pixels off by more than a level |
|---|---|---|
| macOS icons | 16 | 20,977,653 |
| a layer whose shapes this actool can't take apart, so no glass | 1 | 2,120,341 |
| pictures scaled past the canvas's sides, along these, by up to 6 levels | 2 | 116,319 |
| in Dark, a light layer whose fill there is `automatic`, in a group that blurs | 1 | 74,849 |
| in Tintable, a picture with a gradient as its fill, nearly all by up to 2 levels | 1 | 20,443 |
| all others | 57 | 144,027 |

## macOS (2026-12-31)

The macOS images were drawn without glass until here, and scaled from one of 1,024 pixels. Now each size is drawn by itself, with the glass, as Xcode draws it.

**How it was measured.** Images Xcode 27.2 (27B52) made of icons of our own on macOS 27.0.1 (26A434), an M5 Ultra (virtual); nothing else. First 87 of the icons of the section before, compiled for macOS: 52 to learn from, 35 kept (`icon-strokes/material.tsv`). Then sheets
made for the small sizes (`icon-strokes/macedge.py`; `macedge.tsv` has each one's hash): 87 to learn from, 87 of the same kinds to keep, and 84 random ones, 24 and 60. **Of the 87 to keep 50 are the same design as one learned from**, those that need no other value; only 37 say anything new. The lists were pushed before
Xcode drew anything, and the kept images sealed. `mac-drawn.tsv` has the hashes of our images of the kept ones, pushed before those were opened. The images go in seven sizes, 1024 twice among them; the comparisons here are of 1024, 512, 256, 128, 64 and 32.

### The canvas

- An image of 1024, 512, 256, 128 or 64 pixels has a canvas of 824, 412, 208, 104 or 52, at (100, 100), (50, 50), (24, 24), (12, 12), (6, 6). **One of 32 has a canvas of 28 at (2, 2)**, a mask and a shadow of its own, and one round of light instead of three. Those three tables (`mac-mask-32`, `mac-shadow-32`, `mac-rim-32-fields`) are
  worked out from the images of six icons of ours of one plain fill each, N0 to N5: the mask from the white one's edge, the shadow from what lies outside it, the light from the four dark and coloured ones, averaged across the diagonal it comes along. All eight blank icons have Xcode's alpha in every pixel with them.
- **The icon family's image of 16 pixels is the one of 1,024 scaled**, by the resampling of an icon set's (docs/clean-room/actool.md, "Resampling"). Fitted freely, a cubic's scale came to 0.9384 of 1/64; that resampling's is 1023/15, which is that. Given Xcode's own image of 1,024 it gives alpha as Xcode's in all but 5 pixels of an icon
  (31 for 32: with a hair less than a half added in the first pass 3 are left in 83 icons, with the colours worse), and the colours where the icon is opaque but for one level in one value of fifteen. We don't know what that level is.
- *The fill's band*, the slow gradient over a fill, is eight tenths of the canvas high from a tenth down, and a row's place is worked out from the bottom up in 32 bits: `band` in glass.rs. Of the orders of the steps we tried only this one puts every row on Xcode's half.
- *What the filter gives above 1 is kept until the mask*, where a bright channel can so show through; below 0 it is cut before.

### The icon's outline

The line along the edge of a dark icon follows an outline. It is the same for every size: `OUTLINE`, 34 values of x + y by x - y with a natural spline between, was fitted to the edges of three masks and the iPhone's line, which agree on it to a thousandth of a pixel's cover. The line is 1.33458 pixels to each side, twice that at 512 and one and a
half times at 256, by 0.15, soft over what the distance changes by in the 2x2 block. **It goes on along the sides**, which matters where a pixel is as big as the corner.

### Shapes

- *A layer's image takes the pixels its far sides reach, cut down to 1,024ths* and not 256ths: 101.00137 ends at 102. Between 1.00007 and 1.00137 it isn't measured where that changes.
- *A plain rectangle that an upright rectangle clips is the rectangle they share.* **One thinner than 2.5 pixels, before it is cut or after, is drawn as a path**, as an unclipped one is: all 24 of an icon of ours on the canvases of 104 pixels and less.
- *A rounded rectangle alone in a layer with a fill of its own* covers once, like a plain one, where its sides and size are numbers single precision has, and else twice, as drawn through its bounds. 18 of 18 of the iPhone's that are such numbers and the 10 of macOS cover once; of 17 others 13 cover twice, and **4 don't**. (Of the five kept ones, which are of that kind too, three cover twice and two don't; see below.) No arithmetic we tried tells
  those apart. It is up to about 1,000 pixels of an image by up to 41 levels.

### The field on small canvases

- **On canvases of 208 pixels and less the field is kept in 10 bits a channel**, and the distance the flood found, before that, in 510 steps to the most a field holds, which is what a 10-bit format for values below 0 and above 1 has. With it 32 of the 36 squares of `E00`, each at another part of a pixel, are Xcode's in every pixel of the slope at 256.
  Rounding the seeds, or the vectors between the flood's jumps, is wrong in most of them, and so are 511.5 steps and half steps. (What comes before the rounding: see below.)
- *The field of a group's lowest layer ends 8 pixels out* of the pixels the layer takes, within those the group takes.
- *A rim's ends are smoothed over what the field changes by* to the pixels of the block. Beside a lower layer's pixel that is a jump, and **it is 2 pixels at the most**. Of nine bounds from 1.5 to 12, 2 leaves the fewest pixels more than a level off on each of the canvases of 208, 104, 52 and 28; at 824 and 412 none matters.
- *The body turns opaque again over a pixel of its own canvas* outside an edge, not of one of 1,024.

### Distances and light on macOS

Five rules, learned from icons of ours that were already open, by comparing images of Xcode 27.2 with ours pixel by pixel; squares over a lower layer (`E02`, `E06`), whose sides lie at 36 places in a pixel, gave most of it. Nothing but images was looked at.

- **The first jump of the flood is an eighth of the canvas**, up to the next power of two: 128 at 824 pixels (and on the iPhone's 1,024), 64 at 412, 32 at 208, 16 at 104. A vector is a half after each jump, so one that has come from 128 texels away has lost the part of a pixel that it had, and the texel next to a side is then exactly a pixel from it, wherever in its pixel the side is. In the two sheets of squares, pixels off by more than a level for a first jump of 256, 128, 64, 32 and 16: 2,920, **536**, 4,138, 7,270 and 7,718 at 1,024; 2,304, 1,451, **599**, 2,952 and 3,862 at 512; 2,243, 2,243, 896, **518** and 596 at 256; at 104 pixels 681, 681, 681, 658 and **652**, and below that no first jump tells itself from another.
- **The limit up to which an upper layer's field replaces the lower one's is a half**, as the field is. A texel whose upper field is just that half has neither the one nor the other but a mixture: 0.4085 of it is the lower layers' at 824 pixels and 0.2725 at 412, to 0.002 either way. The texels a step of a half further in have none of the lower layer's and those a step further out nothing else. On 24 sides at 824 the edge is 1.03 to 1.28 units (1,024ths of the icon) from the texel and the share is the same. On the iPhone, where the limit is exactly ten steps, the texel is the lower layer's. *We don't know what the two numbers come from.*
- **On canvases of 208 pixels and less a distance is a half before it is put in its 510 steps**, in quarters of a step inside the edge and eighths outside: 1.55 becomes one step, 2.58 two and 8.54 eight, but 7.66 becomes eight and 8.62 nine, which no single threshold does. Rounding that half down, up, to or from the edge is worse, and so are halves twice as fine or as coarse. *The normals come from the distances before either rounding.*
- **The light is 0.2, not 0.18, on canvases of 104, 52 and 28 pixels** (it stays 0.18 at 208), and **the rim is 0.03, not 0.05, at 28**. Of the values tried, the nearest being 0.199 and 0.201 for the light at 104 and 52, 0.189 and 0.207 at 28, and 0.0275 and 0.035 for the rim, each leaves more pixels of the two sheets off at all.
- *The widest step a rim's ends are smoothed over* stays 2 pixels. Before these rules it was only the best of nine; now 2,045 pixels at 256 differ at all with it, 3,993 with 1.75 and 3,720 with 2.25.

Pixels off by more than a level in 220 of our open macOS icons, those with several layers in a group, each row with the rules above it as well:

| | 1024 | 512 | 256 | 128 | 64 | 32 |
|---|---|---|---|---|---|---|
| before | 130,641 | 88,021 | 72,564 | 61,853 | 21,671 | 13,688 |
| a mixture at the limit | 111,107 | 86,925 | 72,564 | 61,853 | 21,671 | 13,688 |
| the first jump | 111,107 | 50,677 | 71,260 | 61,633 | 21,674 | 13,684 |
| a half before the steps | 111,107 | 50,677 | 47,922 | 58,524 | 21,518 | 13,676 |
| the normals before both, the light and the rim | 111,107 | 50,677 | 46,810 | 22,706 | 11,200 | 9,321 |
| icons closer, the same, further | 131, 89, 0 | 199, 21, 0 | 197, 19, 4 | 200, 20, 0 | 191, 26, 3 | 186, 32, 2 |

All 337 of our open macOS icons, against the code before this section (light line along a dark icon's edge included), pixels off by more than a level, and the icons that got closer, stayed and got further:

| image | before | now | closer, the same, further |
|---|---|---|---|
| 1024@2x | 177,404 | 157,870 | 131, 206, 0 |
| 1024 | 176,731 | 157,197 | 131, 206, 0 |
| 512 | 110,214 | 62,100 | 273, 63, 1 |
| 256 | 95,837 | 59,201 | 268, 59, 10 |
| 128 | 81,613 | 27,826 | 278, 59, 0 |
| 64 | 27,403 | 13,454 | 267, 67, 3 |
| 32 | 16,646 | 11,170 | 257, 77, 3 |
| 16 | 2,006 | 2,006 | 0, 337, 0 |

An icon that got further has at most 4 such pixels more at 512, 13 at 256, 7 at 64 and 2 at 32. No icon is exact in all its images yet, and all of these were open while the rules were found.

**The untouched icons.** 64 more of our own (`icon-strokes/fields.py`, seeds 71903 and 26417; `fields.tsv` has each one's hash), 32 to a seed. The rules were frozen and the hashes of our images of them pushed (`fields-drawn.tsv`) before Xcode drew them, once, on a virtual M5 Ultra with macOS 27.0.1 (26A434). The second seed's were opened after the first's had been scored; no rule was changed in between or since. Pixels off by more than a level:

| image | first 32, before | now | closer, the same, further | second 32, before | now | closer, the same, further |
|---|---|---|---|---|---|---|
| 1024@2x | 14,865 | 10,547 | 14, 18, 0 | 12,911 | 8,973 | 15, 17, 0 |
| 1024 | 14,747 | 10,429 | 14, 18, 0 | 12,796 | 8,858 | 15, 17, 0 |
| 512 | 15,026 | 7,411 | 32, 0, 0 | 14,185 | 5,653 | 31, 0, 1 |
| 256 | 11,984 | 6,159 | 32, 0, 0 | 13,255 | 6,839 | 32, 0, 0 |
| 128 | 14,552 | 3,966 | 32, 0, 0 | 14,235 | 3,656 | 32, 0, 0 |
| 64 | 5,011 | 2,255 | 31, 0, 1 | 4,866 | 2,200 | 31, 0, 1 |
| 32 | 2,870 | 1,846 | 30, 2, 0 | 3,038 | 1,890 | 31, 0, 1 |
| 16 | 159 | 159 | 0, 32, 0 | 167 | 167 | 0, 32, 0 |

Further off are the first seed's `x08` (64: from 16 to 18 pixels) and the second's `L0` (512: from 4 to 5), `x13` (64: from 33 to 40) and `x00` (32: from 57 to 61). No icon is exact in any image.

The four sheets `D0` to `D3` test the two shares by themselves. Of the pixels that change with the share at all (16 shares from 0 to 1 tried on each canvas), so many differ from Xcode's, by any amount:

| share on 824 | D0, first | D0, second | D2, first | D2, second |
|---|---|---|---|---|
| *pixels a share changes* | 2,791 | 3,028 | 118 | 102 |
| 0 | 2,607 | 2,889 | 110 | 96 |
| 0.3 | 2,650 | 2,651 | 84 | 69 |
| 0.38 | 757 | 765 | 70 | 61 |
| 0.4 | 155 | 169 | 56 | 53 |
| 0.404 | 111 | 122 | 48 | 46 |
| 0.4085 | 15 | 24 | 49 | 44 |
| 0.413 | 56 | 111 | 53 | 46 |
| 0.42 | 480 | 574 | 56 | 51 |
| 0.45 | 1,154 | 1,230 | 68 | 63 |
| 0.5 | 2,006 | 2,165 | 72 | 69 |
| 1 | 2,684 | 2,786 | 37 | 47 |

| share on 412 | D1, first | D1, second | D3, first | D3, second |
|---|---|---|---|---|
| *pixels a share changes* | 484 | 460 | 93 | 77 |
| 0 | 393 | 357 | 89 | 72 |
| 0.2 | 421 | 413 | 63 | 52 |
| 0.25 | 277 | 253 | 51 | 41 |
| 0.26 | 218 | 193 | 45 | 36 |
| 0.268 | 54 | 62 | 35 | 30 |
| 0.2725 | 30 | 23 | 5 | 2 |
| 0.277 | 44 | 30 | 13 | 14 |
| 0.285 | 152 | 129 | 31 | 27 |
| 0.3 | 210 | 182 | 38 | 34 |
| 0.35 | 439 | 388 | 58 | 53 |
| 0.5 | 462 | 429 | 68 | 55 |
| 1 | 463 | 431 | 70 | 59 |

So the shares are right to better than 0.005: 0.404 and 0.413 on the one canvas and 0.268 and 0.277 on the other, the nearest we tried, leave more pixels off on every sheet that can tell. Which value between those is the exact one these sheets don't say. `D2`, 36 layers of a square each on the canvas of 824, can't tell: it has only some 100 such pixels, 0.404 and 0.413 fit it as well as 0.4085, and in the first half a share of 1 even leaves fewer off (37 against 49). So something else is wrong in it. (Found since: the squares' coverage lies on a sheet, see "Corners, and the sheet of the layers' coverage". With it 3 and 7 of the 103 and 116 pixels a share changes in the two `D2` are off at 0.4085, 12 and 14 at 0.404, 10 and 11 at 0.413, and 76 and 90 at 1.)

What these sheets have left is mostly at the squares' corners: just outside one, a texel with no cover can be inside by its distance along the corner's slanted normal, and Xcode is up to 18 levels darker there. Taking the sign from the cover, or the distance to the seed's point, gains a little on small canvases and loses as much on large ones.

### Corners, and the sheet of the layers' coverage

Learned from the 64 icons of the section before, all open by now, by comparing images.

- **A texel is measured to its seed's edge only where it is no further along that edge than a texel**, and, as before, less than two from the seed; else it is measured to the seed. The seed of a corner's texel has a slanted edge, and drawn on past the corner that comes too near: over a side that covers 0.912 of its texels the second texel out, 1.72 from the seed, was 1.05 from the edge. On seven sheets of 36 squares, pixels off at all by how far along the edge counts:

| canvas | just under 1 | **1 and a thousandth** | 1.01 | 1.03 | 1.06 |
|---|---|---|---|---|---|
| 824 | 8,531 | **8,510** | 8,510 | 8,512 | 8,518 |
| 412 | 6,665 | **6,649** | 6,649 | 6,650 | 6,656 |
| 208 | 3,077 | **3,044** | 3,048 | 3,069 | 3,087 |
| 104 | 1,789 | **1,759** | 1,763 | 1,775 | 1,796 |
| 52 | 1,016 | **1,007** | 1,007 | 1,007 | 1,008 |
| 28 | 1,139 | **1,138** | 1,140 | 1,140 | 1,140 |

  A bound on the length to the seed instead, the larger of its two parts, their sum, or the seed being a neighbour, are all worse on some canvas. Of bounds on the length besides this one, from 1.45 to 9, 2 is the best at 824; at 208 a length of 3 and more leaves 387 pixels off by more than a level and 2 leaves 414, which we don't explain.
- **The coverage that each layer's field is made from lies on a sheet with the other layers'**, packed as the images of layers with a fill of their own are (see "Layers that share a sheet"): 1,024 texels wide, two texels left between, wide ones first, then the highest first. A rectangle's edge is smoothed over 2x2 blocks of the sheet, which shows at its corners. Where 36 squares of 47 texels lie under a large layer of 717 the first 20 are in a row that starts on an odd line and the other 16 in one that starts on an even line, as read square by square off Xcode's image. Every layer of the group is on it, one that fades and a picture too. Two layers don't lie as the others do:
  - *The lowest layer is packed by its height only where it is wide; a narrower one comes last, however high it is, and moves nothing.*
  - *A layer of several shapes that fades as one, in a group with a shadow, takes its room, but its blocks start at its own corner* (`L15`, `U58427x23`). Without a shadow they start at its place there.

Both rules, the second as first frozen, over our 337 open macOS icons, against main, pixels off by more than a level:

| image | before | now | closer, the same, further | furthest back |
|---|---|---|---|---|
| 1024@2x | 157,870 | 156,467 | 106, 217, 14 | 5 pixels |
| 1024 | 157,197 | 155,794 | 106, 217, 14 | 5 |
| 512 | 62,100 | 60,836 | 92, 243, 2 | 1 |
| 256 | 59,201 | 57,045 | 112, 219, 6 | 2 |
| 128 | 27,826 | 26,199 | 143, 190, 4 | 6 |
| 64 | 13,454 | 11,887 | 155, 178, 4 | 1 |
| 32 | 11,170 | 10,723 | 136, 176, 25 | 11 |
| 16 | 2,006 | 2,007 | 0, 336, 1 | 1 |

In our 130 open iPhone icons, Any, Dark and Tintable: 183,544 to 183,409, 173,308 to 173,174 and 209,063 to 208,960; 46, 46 and 41 icons closer, 3, 4 and 2 further off, by a pixel each. None is exact that wasn't.

**The untouched icons.** 66 new ones for macOS, 44 of which are drawn for the iPhone too (`icon-strokes/shared.py`, seeds 50723 and 93181), half to a seed, and 36 sheets of 20 rounded rectangles for the iPhone (`icon-strokes/twenty.py`, seeds 30417 and 84263). `shared.tsv` has the hash of each, `shared-drawn.tsv` those of our images of all 146, written before Xcode draws any. The rectangles are to find which are covered twice; no rule of this section is tested on them. Sheets `W` have lowest layers of 380 to 700 texels, for the bound on that layer.

**What their first half says about the sheet.** The second rule was first frozen (0eec2ec1) with a lowest layer packed by its height from 510 texels, a guess, and with no layer on the sheet that fades and is made of several shapes, nor any picture. The 33 icons of the first half show both wrong, so they are learned from now. Which 2x2 blocks a layer has, of the four it can have, we read by drawing it with each and comparing with Xcode's image, layer by layer. By the width of the lowest layer, the layers above it whose blocks differ between the two ways to pack it, and how many of them say which:

| lowest layer | canvas | icon | packed by its height | last |
|---|---|---|---|---|
| 508 | 824 | `W3` | **4** | 0 |
| 401 | 824 | `W0` | **17** | 0 |
| 363 | 412 | `T1` | 0 | **28** |
| 360 | 412 | `P1` | 0 | **3** |
| 355 | 412 | `K0` | 0 | **14** |
| 353 | 412 | `P0` | 0 | **10** |
| 352 | 412 | `K1`, `K2` | 0 | **13** |
| 301 | 412 | `W7` | 1 | **19** |
| 262 | 824 | `K3` | 1 | **10** |
| 201 | 412 | `W0` | 0 | **20** |
| 179 to 181 | 208 | `P0`, `P2`, `T0` | 2 | **52** |
| 129 and 131 | 208, 412 | `W3`, `K3` | 3 | **30** |
| 91 and 93 | 104 | `K0`, `P1`, `T0`, `T1` | 2 | **83** |
| 65 and 67 | 104, 208 | `W3`, `K3` | 3 | **31** |

So the bound is on the width in texels, whatever the canvas, and **between 364 and 401**; these icons don't narrow it further, and we take 384. (It was 510, half of the sheet, that wide layers are packed first from; that is another rule.) On the canvases of 52 and 28 too few pixels are off to read it.

**Pictures are on the sheet** wherever the icons can tell: at 824 with pictures 271, 451 and 470 texels wide (28 layers say so, 2 not), at 208 with one of 69 (12, 0) and at 104 with one of 35 (12, 0). On the other canvases, and for the other pictures there, the layers beside them have the same blocks either way. No picture was seen off it.

The first half, learned from: pixels off by more than a level, with main and the rules, and in brackets the icons closer, the same and further off than with main:

| image | main | the first rule | both, the second as first frozen | both, as corrected |
|---|---|---|---|---|
| 1024@2x, 33 icons | 52,388 | 52,090 (26, 7, 0) | 51,570 (19, 7, 7) | **51,024** (25, 6, 2) |
| 1024 | 52,123 | 51,825 (26, 7, 0) | 51,305 (19, 7, 7) | **50,759** (25, 6, 2) |
| 512 | 27,120 | 26,821 (26, 7, 0) | 26,297 (24, 7, 2) | **26,172** (25, 6, 2) |
| 256 | 10,672 | 10,182 (29, 4, 0) | 9,069 (27, 4, 2) | **8,825** (30, 3, 0) |
| 128 | 6,954 | 6,629 (26, 7, 0) | 5,758 (24, 5, 4) | **5,350** (27, 5, 1) |
| 64 | 3,866 | 3,688 (26, 6, 1) | 3,665 (22, 5, 6) | **3,493** (24, 5, 4) |
| 32 | 3,108 | 2,715 (20, 12, 1) | 2,737 (20, 10, 3) | **2,711** (21, 9, 3) |
| 16 | 169 | 169 | 169 | 169 |
| iPhone, 22 icons | 45,395 | 45,262 (17, 5, 0) | 45,092 (16, 5, 1) | **44,750** (17, 4, 1) |
| dark | 39,158 | 39,028 (16, 6, 0) | 38,867 (15, 6, 1) | **38,538** (16, 5, 1) |
| tinted | 31,823 | 31,703 (13, 9, 0) | 31,549 (13, 8, 1) | **31,251** (14, 7, 1) |

Further off still, against main: `U50723x11` by 22 pixels at 512, 13 at 128, 5 at 32 and 4 at 1,024, `W2`, `W6`, `W3` and `W7` by 19, 11, 10 and 7 at 64, `U50723x07` by 7 at 1,024, `U50723x04` by 4 at 32, and by 1 or 2 pixels `U50723x10` and, on the iPhone, `U50723x07`. None is exact.

`shared-drawn.tsv` has our images' hashes with the corrected rule, written before the second half is opened.

What this doesn't explain: with two layers on the canvas of 824 a small lowest layer's own blocks aren't where it would lie (`Q4`, `Q6`: up to 9 pixels). With three they are.

**The second half**, opened once after the correction and our images' hashes were pushed (468dbf70). Pixels off by more than a level, and in brackets the icons closer, the same and further off than with main:

| image | main | the first rule alone | the second alone | both |
|---|---|---|---|---|
| 1024@2x, 33 icons | 15,177 | 14,886 (23, 10, 0) | 14,346 (19, 13, 1) | **14,005** (25, 8, 0) |
| 1024 | 14,872 | 14,581 (23, 10, 0) | 14,041 (19, 13, 1) | **13,700** (25, 8, 0) |
| 512 | 10,724 | 10,477 (25, 8, 0) | 10,151 (19, 12, 2) | **9,860** (24, 7, 2) |
| 256 | 11,743 | 11,330 (26, 7, 0) | 10,522 (20, 11, 2) | **10,069** (26, 6, 1) |
| 128 | 7,231 | 6,831 (25, 8, 0) | 5,779 (20, 13, 0) | **5,347** (26, 7, 0) |
| 64 | 3,521 | 3,364 (25, 5, 3) | 3,309 (15, 13, 5) | **3,131** (24, 5, 4) |
| 32 | 2,992 | 2,444 (25, 4, 4) | 3,005 (8, 15, 10) | **2,457** (25, 4, 4) |
| 16 | 163 | 163 | 163 | 163 |
| iPhone, 22 icons | 20,554 | 20,481 (13, 9, 0) | 20,453 (4, 13, 5) | **20,355** (9, 9, 4) |
| dark | 18,702 | 18,626 (12, 10, 0) | 18,603 (4, 13, 5) | **18,502** (9, 9, 4) |
| tinted | 17,214 | 17,141 (11, 11, 0) | 17,113 (4, 13, 5) | **17,015** (8, 10, 4) |

Further off with both: at 512 `U93181x13` (256 to 270) and `U93181x11` (106 to 113); at 256 `U93181x13` (904 to 914); at 64 `U93181x11` (66 to 101), `W4` (134 to 142), and `U93181x04` and `U93181x07` by one; at 32 `U93181x13` by 3, `U93181x06` by 2, `U93181x03` and `U93181x11` by one; on the iPhone `K3` (70 to 89), `K0` (79 to 87), `U93181x11` (301 to 308) and `T3` by one. **At 32 the second rule alone does no good**: 8 icons closer and 10 further off, 13 pixels more in all. On the iPhone, too, the first rule never does harm and the second does with `K3`, `K0`, `K1`, `U93181x11` and `T3`; whether the lowest layer's bound is another there we haven't looked at. None is exact.

Read as before, these icons put every lowest layer where the rule does, and make the range narrower:

| lowest layer | canvas | icon | packed by its height | last |
|---|---|---|---|---|
| 484 | 824 | `W7` | **5** | 0 |
| 481 | 824 | `W3` | **17** | 2 |
| 426 | 824 | `W5` | **4** | 0 |
| 393 | 824 | `W4` | **18** | 0 |
| 361 | 412 | `T0` | 1 | **28** |
| 359 | 412 | `K1`, `P0` | 2 | **26** |
| 353 to 357 | 412 | `K0`, `K2`, `P2`, `T1`, `T3` | 3 | **88** |
| 299 and 301 | 412 | `W1`, `W2` | 0 | **38** |
| 197 and 241 | 412 | `W4`, `W3` | 0 | **37** |

So the bound is **between 364 and 393**. It is still 384 in the code; no icon of ours has a lowest layer between. Pictures are on the sheet here too: at 824 with ones of 279 and 462 texels (20 layers say so, none not) and at 208 with one of 71 (12, 0).

Over the 337 open macOS icons again, with the second rule as corrected: 1,024 157,197 to 155,831 (106 closer, 211 the same, 20 further off), 512 62,100 to 60,714 (96, 236, 5), 256 59,201 to 56,965 (107, 219, 11), 128 27,826 to 26,100 (162, 167, 8), 64 13,454 to 11,837 (167, 161, 9), 32 11,170 to 10,706 (141, 164, 32). At most 37 pixels further, `U58427x10` at 256.

**On the 130 open iPhone icons the correction takes back what the rules won**: Any 183,544 to 183,548 (48 closer, 67 the same, 15 further off), Dark 173,308 to 173,299 (44, 69, 17), Tintable 209,063 to 209,064 (41, 74, 15), at most 39 pixels further (`U20311x22`, `U20311x13`, then `Q5` and `Q7`). As first frozen it was 183,409, 173,174 and 208,960, with 3, 4 and 2 further off. So something of it, the lowest layer's bound or the faded layers' room, isn't so on the iPhone's canvas of 1,024. The rules stay as they were frozen; another for the iPhone needs untouched icons of its own.

The 64 icons of the section before, which the first rule and part of the second were learned from, with both, 1,024 to 32: 19,287 to 18,063, 13,064 to 12,407, 12,998 to 11,395, 7,622 to 6,007, 4,455 to 3,399 and 3,736 to 3,730. At 1,024 35 are closer and 4 further off, by 1 to 5 pixels.

### Blur, pictures and settings out of range

- A blur's sigma is a sixteenth of the canvas times the setting. The smaller copy's texels are sigma / 5.25 of the canvas's pixels apart and counted from the corner of the whole image, not the canvas's. A pass has 2, 3, 4 or 6 taps to each side, by a sigma of up to 0.875, 1.75, 3.5 and more, which gives the reach Xcode's have (3, 5, 5, 7, 7, 7, 11 and
  11 texels at 0.65, 1.2875, 1.625, 1.95, 2.575, 3.25, 3.8625 and 5.25). Where between those the number changes isn't measured.
- The 2x2 blocks of a blurred group's mask begin at the corner of its glass.
- **A PNG layer is first resampled to the pixels it has in the image Xcode makes**, a 1,024-pixel one to 256 in the image of 256, whatever its layer's scale, by the resampling of an icon set's images; then that is drawn into the canvas, always through the cubic. In its shadow's tile it is that image again, halved as before. Seven sheets of steps and discs
  gave it: free fits of one filter left 18 levels at every size, two in a row fell to 256, 128, 64 and 32 for the size between. Without glass (`P1`) that is Xcode's within two levels at every size. On the iPhone a lone flat picture's shadow, 1,021 of 1,024 pixels of its size in the notes of the section before "for no reason known", is one resampled to
  256 at once: 1023/255 of a texel apart, not 4. `P07` has 1,129 pixels off for 3,161, `P02` 757 for 580. On macOS it isn't so, its shadow is as large as it is.
- An opacity outside 0 to 1 is an error, in Xcode's words. A blur outside 0 to 1 is drawn as the nearest of them, a translucency below 0 as 0. A shadow's opacity below 0 lightens, by a rule we don't have; there is a warning.

### What each rule does

Pixels off by more than a level in the images of 71 of the 159 icons learned from, with every rule and without the one named, at four sizes; none is there that no image asks for. `data/mac_icons.txt` has up to six pixels of Xcode's for each, which the unit test `mac_pixels` draws.

| without | 256 | 128 | 64 | 32 |
|---|---|---|---|---|
| (all rules) | 14,614 | 12,919 | 4,510 | 2,561 |
| the line along the outline | 41,881 | 24,441 | 10,140 | 5,478 |
| the outline going on along the sides | 14,854 | 13,159 | 4,830 | 2,857 |
| the band by its own steps | 15,474 | 13,419 | 4,598 | 2,569 |
| above 1 kept until the mask | 14,812 | 12,957 | 4,526 | 2,567 |
| the rims' soft edge outside a shape | 26,716 | 18,250 | 7,104 | 3,766 |
| fields in 10 bits | 33,997 | 15,437 | 4,876 | 2,604 |
| distances in steps | 30,915 | 14,291 | 5,066 | 2,644 |
| the body opaque over a pixel of its canvas | 16,720 | 14,408 | 5,036 | 2,974 |
| the body's weight cut to 0 and 1 (a translucency of 1.5) | 16,269 | 13,333 | 4,620 | 2,587 |
| a rim's end over 2 pixels at the most | 17,204 | 15,043 | 5,443 | 2,884 |
| the lowest layer's field 8 pixels out | 14,646 | 12,919 | 4,510 | 2,561 |
| a lower layer's own steps | 14,616 | 12,919 | 4,510 | 2,573 |
| a layer's far sides cut to 1,024ths | 15,293 | 13,186 | 4,667 | 2,561 |
| a clipped rectangle as the one they share | 14,924 | 13,153 | 4,617 | 2,575 |
| a thin one as a path | 14,622 | 13,140 | 4,617 | 2,575 |
| rounded rectangles: all once | 14,683 | 13,033 | 4,555 | 2,662 |
| rounded rectangles: all twice | 14,725 | 12,969 | 4,532 | 2,583 |
| the blur's copy from the image's corner | 17,524 | 12,987 | 4,510 | 2,561 |
| the blur's taps | 14,614 | 13,344 | 4,512 | 2,662 |
| a blurred group's blocks from its glass's corner | 14,787 | 13,178 | 4,670 | **2,521** |

The last is worse with the rule at 32, where nothing blurred is close yet.

The pictures' rule came after this table: the five sheets with pictures have 763 such pixels with it at 512, 1,752 at 256, 538 at 128, 200 at 64 and 156 at 32, and 8,732, 3,899, 1,743, 769 and 393 without.

### What the kept icons show

The rules above were frozen and our images' hashes pushed (0d391e60) before the kept images were opened, once. Pixels off by more than a level, with main and with these rules:

| image | 35 of the section before, designs known from the iPhone | 37 for the small sizes, new designs | 60 random |
|---|---|---|---|
| 1024, for 512 points | 12,803,021 → 72,023 | 12,888,003 → 204,068 | 25,698,025 → 28,464 |
| 1024 | 12,803,013 → 4,865 | 12,888,003 → 11,572 | 25,698,025 → 22,258 |
| 512 | 3,238,103 → 5,292 | 3,287,051 → 11,517 | 6,446,152 → 26,445 |
| 256 | 896,462 → 6,297 | 919,411 → 9,378 | 1,730,760 → 22,677 |
| 128 | 280,221 → 4,667 | 294,925 → 14,764 | 517,185 → 14,859 |
| 64 | 76,249 → 2,124 | 83,763 → 4,940 | 134,955 → 4,910 |
| 32 | 27,087 → 1,611 | 30,721 → 2,803 | 47,497 → 3,410 |
| 16 | 4,724 → 205 | 6,242 → 178 | 8,970 → 434 |

**All 132 are closer at every size, none is further off, and none is exact at any.** The opacity is Xcode's in every pixel from 1,024 to 32; at 16 it is off by one level in 663 pixels, and where an icon is opaque no colour is more than one level off. The other 50 kept icons are the same designs as learned ones: 46 have the same images as those from Xcode, pixel for pixel, and four, with an opacity outside 0 to 1, are errors with Xcode and here.

On the iPhone, where these rules change little, the 60 random icons go from 73,433 pixels off by more than a level to 65,889 in their 180 images: 52 images are closer, and 3 are further off, by one pixel each. **Of six kept rounded rectangles, one design at three scales, two got worse.** Five of them have a fill of their own, and sides that aren't numbers of single precision, so each covers its edge twice now, where it covered once before. At scales of 1 and 1.2 Xcode's do (3,133, 3,468 and 3,124 pixels off before, 18, 117 and 10 now), at 0.8 they don't (50 and 16 before, 2,532 and 2,496 now, up to 41 levels). It stays as it was frozen, and there is a warning now for every such rectangle.

**One thing we had left out.** There are two images of 1,024 pixels, one for 1,024 points and one for 512 points at twice the scale, and until the kept icons were open we had only looked at the first; that is what 1024 stands for wherever these notes don't say otherwise. Xcode's two are the same for 249 of 337 icons of ours, repeated ones counted. In the others, the dark ones, the line along the edge is twice as wide in the second, as it is at 512, and with the rules above ours wasn't: some 6,200 pixels off by up to 36 levels. Icons of their own settled it ("The line along a dark icon's edge", below).

What changed after that is the warning about rounded rectangles, and the numbers in the ones about macOS and soft light.

### The line along a dark icon's edge

Two rules, each written down and pushed with the hashes of our images before Xcode drew the icons that test it (`macround.py`, `onechange.py`; Xcode 27.2, build 27B52, on macOS 27.0.1, build 26A434, Apple M5 Ultra).

**The image of 1,024 pixels for 512 points has the line of 512 pixels**, twice as wide as the one for 1,024 points. Learned from the icons that showed it; tested on 20 icons drawn afterwards. Pixels of that image off by more than a level: 37,886 without the rule, 10,347 with it. Five icons are closer, from 6,219 to 6,261 pixels each to between 25 and 54; 14 are as they were; one was further off, 6,218 to 9,652, because it has no line at all in Xcode's image, in neither of the two. That one gave the second rule.

**A gradient has the line only if both its colours are dark** (lightness in Display P3 below 0.2). Until then the average of the two decided, as it does for whether a light layer takes the background's colour in Dark. Of 93 backgrounds of two colours in the icons open at the time only that one, of 0.24 and 0.08, tells the two readings apart, so 32 icons with two colours close to 0.2 on either side were made, in two halves; the second was opened after the first had shown no difference. The line, or its absence, is Xcode's in all 32, in 24 macOS drawings and 32 for the iPhone; the average is wrong in 19 of them. Pixels off by more than a level:

| | average | both dark |
|---|---|---|
| macOS, 1,024 for 512 points, 24 images | 149,705 | 708 |
| macOS, 1,024 for 1,024 points, 24 images | 93,933 | 687 |
| iPhone, Any, 32 images | 149,974 | 1,347 |
| iPhone, Dark, 32 images | 41,088 | 1,200 |
| iPhone, Tintable, 32 images | 1,373 | 1,373 |

None of these images is further off than before, and none is exact. Of the 1,347 pixels in the iPhone's Any, 1,213 lie inside the grey circle each icon has, within 20 pixels of its edge, and 922 are two levels off.

### What is still far from Xcode, by size

Pixels off by more than a level in the macOS images of 420 icons of ours, learned, kept and untouched, without repeats, by what the icon has (one with a shadow of a negative opacity is left out: 31,087 pixels at 1,024). The last 66 of them are those of the sheet of coverage, harder than the ones before:

| | icons | 1024 | 512 | 256 | 128 | 64 | 32 |
|---|---|---|---|---|---|---|---|
| shapes only | 328 | 90,038 | 51,174 | 42,888 | 25,937 | 16,026 | 14,050 |
| glass that blurs | 41 | 27,563 | 5,449 | 8,116 | 4,511 | 1,999 | 1,501 |
| a PNG layer | 34 | 24,864 | 21,720 | 18,494 | 5,784 | 1,571 | 2,238 |
| both | 17 | 11,468 | 11,322 | 7,776 | 3,333 | 1,071 | 986 |

- *Five of the new sheets*, `K2`, `T2` and `W1` and `W2` of the first half and `T2` of the second, have 45,168 of the shapes' 90,038 at 1,024, half. In the three we looked at (`K2`, `T2`, `W1` of the first) most are two or three levels off, the furthest 49. What they lack isn't looked at yet.
- *A rounded rectangle with a fill of its own*: 1,081 pixels at 1,024, along its straight sides, where the same rectangle without one has 17 (the untouched `L1` and `L0` of seed 26417). At another place (seed 71903) it has 63 and 8. The rule isn't known.
- *Shapes*, the largest group: a layer of many shapes has rows along their edges whose cover we don't have; thin curved strokes; single pixels at corners, by up to all 255 levels. An icon has some 140 such pixels at 1,024 and 80 to 125 at 512, 256 and 128.
- *Pictures*: some 700 pixels an icon at 1,024, 570 at 512 and 256. Along their edges and in their shadows; the rule for the edge's cover isn't known.
- *Blurs*: at 1,024 four sheets with a blur of 1 and more (`V5` to `V8`) have 4,141 pixels each, the other 33 icons some 300. Where the number of taps changes isn't known between the widths measured, and at 32 nothing blurred is close.
- *The last level at 16*, in one opaque value of fifteen.

## A rectangle covered a third time, and the iPhone's sheet (2027-01-01)

A plain rectangle's mask in the glass is its smoothed coverage times that of its bounds once more. In some layers of our older icons it is times that twice: with one more cover the five worst sheets go from 5,855 to 11,889 pixels off by more than a level to between 50 and 613. It is so in lowest layers and in lone ones, on all sides alike, and sizes a power of two apart agree, so it looks like single precision.

**What is tried, written down before Xcode's images of `icon-strokes/third.py` are opened.** x and w are a rectangle's numbers on an axis, K the canvas's share of 1,024, f rounding to single precision, S = f(x), D = f(w), E = f(x + w). The far side can be had from the corner (E) or from the corner and the size (S + D); a third cover is what a clip to the one would leave on the other. Either axis is enough. The ways to compute it that we can think of:

1. E < f(S + D), before the scale.
2. f(K E) < f(K f(S + D)): each far side rounded, then scaled.
3. f(K E) < f(f(K S) + f(K D)): corner and size scaled first.
4. f(K (x + w)) < f(f(K x) + f(K w)): scaled before any rounding.
5. f(E - S) < D: the sizes compared, before the scale.
6. f(f(K E) - f(K S)) < f(K D): the sizes, after it.
7. f(K f(S + f(E - S))) < f(K f(S + D)): the far side from the corner and a size that was had from the two sides.

On the 136 cases of the older icons, 19 of them with the third cover, the best of a wide search was 7 with ties of f(E - S) going to D (134); that one is scored too, as 8, but picked by search. A form counts only if it is right in every case that can be read in the half to learn from.

**None of them holds, so the third cover stays out.** Xcode 27.2 drew both halves of `third.py`'s icons once, for macOS and the iPhone. In the half to learn from, 152 plain rectangles can be read on three groups of canvases, 435 cases in all: the iPhone's (147 cases, 18 with the third cover), macOS's of 824 and 412 (145, 33), and those of 208, 104 and 52 (143, 25). Cases each form gets right:

| form | iPhone, of 147 | 824 and 412, of 145 | 208 and less, of 143 | all, of 435 |
|---|---|---|---|---|
| 1 | 99 | 111 | 104 | 314 |
| 2 | 99 | 120 | 119 | 338 |
| 3 | 99 | 93 | 93 | 285 |
| 4 | 99 | 93 | 102 | 294 |
| 5 | 96 | 110 | 103 | 309 |
| 6 | 96 | 84 | 86 | 266 |
| 7 | 108 | 128 | 127 | 363 |
| 8 (by search) | 117 | 136 | 134 | 387 |

Form 8, right in 134 of 136 older cases, fails in 48 of 435 new ones: it was right there by chance. It misses no rectangle that has the third cover, and nor do 1, 2, 5 and 7; what they get wrong are rectangles they say have it and don't. So the far side from the corner and the size lying beyond the one from the two sides looks necessary, and something else decides too. A search among pairs of such comparisons on these same cases reached 417 at best, and what it leaves is spread over every canvas; we don't use it.

What else these icons show: the third cover comes in lone layers and in every group, and hardly in rounded rectangles: 1 of the 119 that can be read has it, where 25 of the plain ones with the same numbers do. So whatever decides isn't in the numbers of the bounds alone, or a rounded rectangle's are had in another way. The kept half hasn't been looked at for this; it is there for the next form.

### The iPhone's sheet, and which lowest layers come last

Read off as in the section on the corners: each layer drawn with its blocks in each of the four ways, the one nearest to Xcode's image counts where it is clearly nearest. Learned from: our 174 open iPhone icons and 484 open macOS ones, and of `third.py`'s first half its 15 sheets `P`, where the lowest layer is 445 to 645 pixels wide.

**On the iPhone the coverage of a group's layers is on a sheet of 1,280 by 1,280**, with columns of 640, packed as the one of 1,024 that macOS has on all its canvases. Of the older icons 25 have layers above the lowest that can be read, 210: this sheet has the blocks right for 206, one of 1,024 for 119. The images of layers with a fill of their own stay on sheets of 1,024 there too; that was read before, on the iPhone's icons.

**The lowest layer comes last where it takes less than about an eighth of the sheet, and by its height otherwise.** We had it by its width, from 384 texels. The sheets `P` are against that: at 824 pixels lowest layers of 359 to 382 texels are packed by their heights (41 of the 45 layers that tell, 1 says last), at 412 ones of 363 come last. What does separate all of them, on both sheets and all canvases, is the area. Layers above the lowest whose blocks differ between the two ways, by the lowest one's share of its sheet (canvases of 104 and more):

| lowest layer's share | sheet | lowest layers | by its height | last | layers that tell |
|---|---|---|---|---|---|
| under 0.1 | 1,024 | 66 | 24 | **857** | 886 |
| 0.1 to 0.1246 | 1,024 | 17 | 3 | **147** | 150 |
| 0.1473 to 0.2 | 1,024 | 13 | **97** | 1 | 101 |
| over 0.2 | 1,024 | 20 | **200** | 2 | 202 |
| 0.102 and less | 1,280 | 3 | 2 | **7** | 10 |
| 0.1478 to 0.2 | 1,280 | 10 | **111** | 2 | 115 |
| over 0.2 | 1,280 | 13 | **119** | 2 | 122 |

The bound is **between 0.1246 (363x360 on 1,024) and 0.1473 (393x393)**. No icon of ours has a lowest layer between; we take an eighth, 0.125 (made narrower, and one for each sheet, further below). A lowest layer wider than half the sheet goes first, as every wide one does: of 641 and 646 on the iPhone, where 637 is still packed by its height. On 1,280 only three small ones tell, `K3` of both halves and one older icon.

On the 15 sheets `P` the blocks are now right for 200 of 203 layers on the iPhone (82 before) and for 1,073 of 1,085 on macOS (1,033 before).

Pixels off by more than a level with both, before and after, and how many icons got closer, stayed the same and got further off:

| learned from | image | before | after | closer, same, further |
|---|---|---|---|---|
| sheets `P`, 15 | iPhone, Any | 2,157 | **1,145** | 15, 0, 0 |
| | Dark | 2,180 | **1,156** | 15, 0, 0 |
| | Tintable | 2,170 | **1,153** | 15, 0, 0 |
| older icons, 130 | iPhone, Any | 183,548 | 183,495 | 5, 122, 3 |
| | Dark | 173,299 | 173,247 | 4, 122, 4 |
| | Tintable | 209,064 | 209,023 | 3, 122, 5 |
| `corner.py`'s, 44 | iPhone, Any | 65,105 | 64,850 | 15, 26, 3 |
| | Dark | 57,040 | 56,751 | 16, 26, 2 |
| | Tintable | 48,266 | 47,967 | 15, 27, 2 |
| all, 484 | macOS, 1,024 | 4,829 in the 8 that change | 4,579 | 6, 476, 2 |

On macOS no image under 1,024 changes. Further off there: `U50112x03` by 5 pixels and `U20311x00` by 3. On the iPhone: `U50723x04` by 307 in Any and 296 in Dark, `U58427x58` by 13, `U58427x31` by 4 and 7, `U93181x11` by 6, `K0` of the first half by 3, `U58427x24` by 3 in Dark, `U20311x00` by 1; in Tintable the same ones and `U58427x38`, by no more. In `U50723x04` a layer 424 texels wide now starts elsewhere; drawn in each of the four ways it is 489 to 623 pixels from Xcode's, so none fits and something else is wrong with it.

The rule was written and the hashes of our images of the kept sheets `P` (`third-drawn.tsv`) pushed before Xcode's were opened. The kept half's other sheets stay closed, for the third cover.

**Untouched**: the 15 sheets `P` of the kept half, opened once after 7dc64ad1 was pushed. Pixels off by more than a level: iPhone, Any 19,261 to 18,269, Dark 19,493 to 18,487, Tintable 19,204 to 18,202, all 15 closer in each; macOS at 1,024 7,523 to 7,382 (2 closer, 13 the same), the smaller images the same. Blocks where Xcode's are: 195 of 200 layers on the iPhone (75 before), 1,031 of 1,042 on macOS (1,017 before). All lowest layers with more than one layer to tell are on the rule's side of the bound: 20 of 0.0027 to 0.0682 of the sheet last, 28 of 0.1488 to 0.2718 by their height. None lies between 0.1246 and 0.1473, so the range stays.

Nearly all that is left in them is in `P07`, `P04` and `P05` on the iPhone (11,343, 3,993 and 1,706) and `P14` and `P04` on macOS (3,750 and 2,372), before as after. Their lowest layers are plain rectangles; whether it is the third cover hasn't been looked at, but the sums hint at it, so the lowest rectangles of these sheets aren't untouched for it any more.

**To look at next.** Seven more lowest layers under an eighth have one layer to tell, and it speaks against the rule: it is the lowest itself. Where such a layer's own blocks can be read they start at its own corner in 13 of 16 here and in 44 of 69 of the icons learned from, where its place as the last one is right in 6 and 30. So it may not come last but not be on the sheet at all. That needs other icons than these to be tested on.

### Where a small lowest layer's own blocks start

Written down before Xcode draws `icon-strokes/lowest.py` (its list, `lowest.tsv`, is pushed first; `first` is to learn from, `second` stays closed until the rule and our images' hashes are pushed). In our open icons 72 of the 100 small lowest layers that can be read start at their own corner. All do where the lowest is a circle and the largest of its group; the others are mostly rectangles, which may be covered a third time and then read wrong, or lie under a larger layer. The ways we can think of:

1. It isn't on the sheet: its blocks start at its own corner, always.
2. It comes last on the sheet, as the code has it now.
3. It is packed by its height like the others, for itself, though the others' places say it isn't there.
4. Its own corner where it is larger than each layer above it, 2 otherwise.
5. It starts a row of its own below all the others, on the left.

The same icons have lowest layers of 0.119 to 0.148 of the sheet, in the range where the bound between small and large ones is still open.

**What the first half says, learned from.** Drawn by Xcode 27.2 and read as before. Where the lowest layer's own blocks can be read (84 images of sets `A` to `F` and `H`), each of the five ways is right for so many:

| set | 1, its own corner | 2, last | 3, by its height | 4, by what is above | 5, a row below |
|---|---|---|---|---|---|
| `A`, of 18 | 9 | **17** | 13 | 13 | 6 |
| `B`, of 14 | 10 | **13** | 13 | 13 | 7 |
| `C`, of 13 | 4 | **8** | 5 | 5 | 3 |
| `D`, of 10 | 7 | **10** | 7 | 7 | 7 |
| `E`, of 12 | 8 | **12** | 12 | 12 | 4 |
| `F`, of 14 | 5 | **12** | 8 | 8 | 7 |
| `H`, of 3 | 2 | **2** | 2 | 2 | 1 |
| all, of 84 | 45 | **74** | 60 | 60 | 35 |

Of the ten that way 2 misses five are in `C`. So it **does come last on the sheet**, as the code has it, and no code changes for that. What the older icons hinted at, that it isn't on the sheet, isn't confirmed: their lowest layers are mostly rectangles or lie under larger ones, and most of those readings are close calls.

**The bound**, from the circles `G`. The layers above the lowest whose blocks tell the two ways apart, by what they show:

| sheet | lowest layer | share of the sheet | last | by its height |
|---|---|---|---|---|
| 1,280 | 444x444 | 0.1203 | 9 | 0 |
| | 450x450 | 0.1236 | 7 | 0 |
| | 456x456 | 0.1269 | 9 | 0 |
| | **462x462** | 0.1303 | 3 | 0 |
| | **468x468** | 0.1337 | 0 | 11 |
| | 474x474 | 0.1371 | 0 | 11 |
| | 480x480 | 0.1406 | 0 | 4 |
| | 487x487 | 0.1448 | 0 | 9 (and 1 neither) |
| 1,024 | 358x358 | 0.1222 | 9 | 0 |
| | 363x362 | 0.1253 | 8 | 0 |
| | 367x367 | 0.1284 | 8 | 0 |
| | 372x372 | 0.1320 | 10 | 0 |
| | **377x377** | 0.1355 | 8 | 0 |
| | 382x382 | 0.1392 | none tells | |
| | **386x386** | 0.1421 | 0 | 12 |
| | 393x392 | 0.1469 | 0 | 13 |

The two ranges don't meet: 213,444 to 219,024 texels on 1,280 are 0.1303 to 0.1337 of it, 142,129 to 148,996 on 1,024 are 0.1355 to 0.1421. So it isn't one share of the sheet. Nor is it a width, a height or their sum: on 1,024 one of 359x437 goes by its height and one of 377x377 last, on 1,280 ones of 461x362 and 325x496 come last. Nor have we found one that takes in the canvas or the other layers. **Each sheet gets a bound of its own, the middle of its range: 216,234 texels on 1,280 and 145,562 on 1,024.** Inside the ranges the code may be wrong. An eighth, as we had it, was wrong for six of these sixteen: 456 and 462 on 1,280, and 363x362, 367, 372 and 377 on 1,024. None of our older icons has a lowest layer between an eighth and the new bounds.

With the new bounds the blocks of the layers above the lowest are right for 1,095 of the 1,100 that can be read, on both platforms and all canvases.

The circles `G` of the first half, pixels off by more than a level with an eighth as the bound and with these:

| image | an eighth | these | closer, same, further |
|---|---|---|---|
| iPhone, Any | 1,922 | **1,725** | 2, 6, 0 |
| Dark | 1,932 | **1,735** | 2, 6, 0 |
| Tintable | 1,961 | **1,760** | 2, 6, 0 |
| macOS, 1,024 at 2x | 1,936 | **1,465** | 4, 4, 0 |
| 1,024 | 1,872 | **1,401** | 4, 4, 0 |

The smaller images for macOS don't change. The rule was written and the hashes of our images of the second half (`lowest-drawn.tsv`) pushed before Xcode's were opened.

**Untouched**: the second half's 50 icons, opened once after cde475f0 was pushed.

*Where the lowest layer's own blocks start* holds: last on the sheet is right for 83 of the 98 images that can be read, the other ways (1, 3, 4, 5) for 47, 54, 57 and 30. In `D`, where only the place is changed, it is 12 of 12 and the others none. Seven of the 15 misses are in `C`, the lowest layer under twelve small ones, as in the first half; `H`, the random ones, doesn't tell 1, 2 and 3 apart (5 of 8 each).

*The bound* holds on 1,024 and **doesn't on 1,280**. The eight circles on each, in the order of their sizes:

| sheet | last | by its height |
|---|---|---|
| 1,280 | 445, 452x451, 458 | **463**, 469, 477, 483, 485 |
| 1,024 | 358, 364, 368x369, 373, 378x377 | 384, 388x389, 391x390 |

463x463 is 214,369 texels, under the bound we had put at 216,234; all 15 layers that tell there say by its height. Every other one is on the bound's side. Pixels off by more than a level, with an eighth as the bound and with the two:

| image | an eighth | these | closer, same, further |
|---|---|---|---|
| iPhone, Any | **4,053** | 4,178 | 1, 48, 1 |
| Dark | **4,056** | 4,177 | 1, 48, 1 |
| Tintable | **4,185** | 4,305 | 1, 48, 1 |
| macOS, 1,024 at 2x | 4,523 | **4,189** | 4, 46, 0 |
| 1,024 | 4,123 | **3,789** | 4, 46, 0 |

Further off: `G3` on the iPhone, 206 to 421 in Any, the circle of 463. Closer there: `G2`, 325 to 235. The smaller images for macOS are the same with both. The blocks of the layers above the lowest are right for 1,065 of 1,083; 16 of the 18 others are in `G3`.

Both halves together leave **213,444 to 214,369 texels on 1,280** (462x462 and 463x463) and **142,506 to 147,456 on 1,024** (378x377 and 384x384). These sheets are used up for that: a bound put between the two on 1,280 needs new icons.

### How the image below a blurred group is copied smaller (2027-01-01)

Learned from icons already open (`V4` to `V6`, `Q0` and random ones of `macedge.py`), none of it tested on others yet. How it was measured: our own image of an icon is drawn again with the blurred image nudged by 0.02 up and down in each channel, which gives the slope of every pixel of the picture; with those the difference between Xcode's picture and ours becomes what the blurred image should have been changed by. Against that we compared widths of the kernel, sizes and places of the copies, and ways to draw them.

- **The weights of the blur are a Gaussian's divided by its sum over the texels up to three sigma to each side, rounded down**, and the first takes what the others leave of a half. We had divided by the whole Gaussian, and the shadow's measured weights already were as said here. Where the copy is made in one step that is all: at 412 pixels the best width is 5.2502 texels (5.25 expected), and the pixels that differ go in `V4` at 824 to 3,920, in `Q0` on the iPhone to 5,377.
- **Where the copy is made in two steps, the first is to twice the copy's texels and the second halves it, as we had it, but the blur after that is narrower: 5.178 texels**, the square root of 5.25² - 0.75. Measured: 5.1774 on the iPhone and 5.1787 on macOS at 824.
- **Which two texels the second step makes one of isn't always the first and second, third and fourth.** It is on its own for across and down: of `V6` on the iPhone even across and odd down, of `V5` on macOS at 824 odd both ways. With that and the width the differing pixels go from 84,337 to 20,852 in `V6`, and in `V5` at 824 to 12,465; what is left shows no pattern.

Where the pairs begin has to come from where the blurred part begins. Only these two icons show it, four readings in all; the others have nothing with sharp edges below the glass. In texels of the first step the glass begins at 26.25 (even), 32.81 (odd), 46.64 (odd) and 53.20 (odd). The ways we can think of, written down before Xcode draws `icon-strokes/blur.py`:

1. The blurred part is the glass's bounds and three sigma more to each side, and the first step's copy begins at the texel that holds its corner. Fits all four.
2. The same, but never before the image's own corner. Fits all four.
3. The glass's corner to the nearest texel. Fits all four by the corner itself, three by the pixel it lies in (46.49 for 46.64).
4. The glass's corner rounded down. Fits two.
5. It begins at the image's corner always, as we have it. Fits one.

1 and 2 too only fit by the corner itself. With three sigma of the narrower blur they don't: down in `V5` the copy would begin at an even texel.

**What the list also has:**

- *The iPhone's bound.* From the 50 icons opened above, both halves: between 462x462 and 463x463 texels. The guess is the middle, 213,907. On macOS' sheet the middle of what both halves leave is 144,981. Ellipses 380 wide and 560 high and the other way round, with an area just under and just over, tell whether it is the area; by width, height or their sum they would go other ways than the circles.
- *A small lowest layer under twelve small ones.* 17 of the 29 that can be read start where the last one on the sheet does. The guesses: that, or on a row of its own below the others (9 of 29).
- *From which blur on the copy is made in two steps.* We have it from eight times smaller, between 7.3 and 9.3 measured: a blur of 0.656 on the iPhone and 0.816 at 824 pixels.
- *Blurs under 0.14*, where the number of taps changes.

`first` is to learn from. `second` stays closed until the rules and the hashes of our images are pushed.

**What the first half says, learned from.** Drawn by Xcode 27.2; the 38 icons with a blur for the rules below, the others for the bound.

*Where the blurred part begins.* None of the five ways. Read as before, by drawing each icon with the pairs beginning at an even and an odd texel, across and down: 32 readings are clear, and one way gives all of them:

- The part is the glass's whole pixels, one more on each side, and 15 of the small copy's texels (30 of the first step's). 16 gives the same in every icon; we take the 15 the weights below ask for.
- It goes no further than the picture's margin, one pixel around the icon. Where the glass itself goes further, it does by that one pixel.
- Its ends are on whole texels of the first step, rounded outwards, and one texel more is taken on each side.
- The pairs the second step makes one of begin there, and the blur repeats the part's own first and last texels, not the picture's.
- Glass far larger than the icon would make a copy as large. Ours leaves out whole texels further out than a pass reaches, an even number where there are two steps: beyond the margin they are all the same, so the image is too. That is for memory, and not read from Xcode.

*Around the icon there is only the fill.* The margin isn't the icon's edge again: what lies below the group doesn't go on there. It shows where glass lies near the edge. The squared differences from Xcode's iPhone image, with the edge's pixels repeated and with the fill alone: `S08` 1,568,274 and 50,023, `S09` 2,991,658 and 11,125, `P11` 88,672 and 17,378.

*One step or two.* The bound of eight times is right: on the iPhone a blur of 0.653 (7.96) is one step and 0.66 (8.05) two, on macOS at 824 0.81 (7.95) one and 0.82 (8.05) two.

*What the weights are divided by* isn't the Gaussian's sum up to three sigma, as guessed above, but **over 15 texels to each side, whatever the sigma**; at 5 texels and more the two are the same. Nearly all of a narrow one lies within 15 texels, so that its weights are divided by 1. With the iPhone's images, the squared differences from Xcode's by what is divided by:

| | sigma | 0.994 | 0.9985 | 1 | 1.003 | three sigma | 15 texels |
|---|---|---|---|---|---|---|---|
| `T1` | 1.28 | 7,727 | 4,937 | **3,932** | 5,086 | 7,245 | 3,932 |
| `T3` | 2.56 | 25,859 | 10,516 | **5,670** | 14,375 | 15,630 | 5,670 |
| `T4` | 3.84 | 19,935 | 7,779 | **3,981** | 11,819 | 10,536 | 4,010 |
| `T5` | 5.12 | 22,269 | 9,022 | 15,888 | 28,989 | 4,984 | **4,984** |

*How many taps.* Each icon of the first half at each of macOS' sizes, and the iPhone's `T0` to `T2`, drawn with one to six taps to a side, each of two texels:

| taps | nearest at sigmas of | our bound |
|---|---|---|
| 1 | 0.515 to 0.52 (and 0.325 to 0.39) | 0.58 |
| 2 | 0.64 to 1.143 | 1.2115 |
| 3 | 1.28 to 1.92 | 1.935 |
| 4 | 1.95 to 3.25 | 3.545 |
| 6 | 3.84 and more | |

(At 1.95 three and four are equally near here; four is from the older icons.) Five is never nearest. We had 0.875, 1.75 and 3.5, by twice the width each time, and two at least. `T2`'s iPhone image, 1.92, had 12,843 pixels off with four and has 3,411 with three. The bounds are the middles of what lies between; what the steps come from isn't known.

*The normals' blur isn't divided by such a sum.* With it 10 of 12 icons are further from Xcode's and 2 the same.

*Not understood.* `T6` on the iPhone and `T7` on macOS at 824 have 19,712 and 10,771 pixels off, nearly all by one level, where the other `T` have some 3,000. Both are the only ones with a copy made less than 1.25 times smaller (1.22 and 1.18) on a large canvas. Edges below their glass lie up to 0.09 pixels from where Xcode's do, some up and some down. Another scale of the copy, or none, is further off.

*Glass larger than the icon.* `R2`'s has no side on the canvas. On macOS' canvases of 208 pixels and less our field was nonsense there: the distance, which is endless, was put in steps. It is as far inside as can be, as on the larger ones. At 104 and less Xcode's has a band of 6 pixels along the canvas's edge, some 4 levels from ours; that isn't known.

*The bound isn't on the area.* The nine lowest layers of `BP` and `BM` are all packed by their height (each drawn both ways, all nine are nearer that way). Two of them have less area than the circle that comes last in the first list:

| sheet | comes last | by its height |
|---|---|---|
| 1,280 | 462x462: 213,444 texels, 924 wide and high together | 381x558: 212,598, **939**; 561x379: 212,619, **940**; 463x463: 214,369, 926 |
| 1,024 | 378x377: 142,506, 755 | 323x446: 144,058, 769; 381x380: 144,780, 761 |

What fits all the sheets read so far, these and the older ones, is **width and height together**: up to 924 last and from 926 by its height on 1,280, up to 755 and from 761 on 1,024. The diagonal fits as well. The longer side doesn't, nor the height: one of 325x496 comes last. The total area of a group's layers, and where the lowest would end on the sheet, don't either. We take 925 and 758. No lowest layer much longer than it is wide has been read but that one, and why there is a bound, or what the two have in common, isn't known.

The value 213,907 above, from the 50 icons opened before, is given up with the area. The second half has two ellipses of 0.8% less area than that and two of 0.8% more: by the area the first two would come last, by width and height together all four are packed by their height.

*Under twelve small ones* (`C`) the two ways differ in five of the eight images, and in all five the layers are where they are with the lowest last. Nothing new about its own blocks.

Pixels off by more than a level in the first half's 38 icons with a blur, with the rules before these and with these, and how many icons are closer, the same and further off:

| image | before | with these | closer, same, further | differ at all |
|---|---|---|---|---|
| iPhone, Any | 484,821 | **17,469** | 35, 2, 1 | 1,148,573 to 337,783 |
| Dark | 466,945 | **10,933** | 35, 3, 0 | 887,643 to 175,917 |
| Tintable | 507,217 | **11,307** | 35, 3, 0 | 863,624 to 122,174 |
| macOS, 1,024 (the same at 2x) | 289,119 | **10,012** | 35, 3, 0 | 703,283 to 166,059 |
| 512 | 74,491 | **2,552** | 32, 6, 0 | 180,169 to 34,310 |
| 256 | 39,323 | **1,673** | 33, 5, 0 | 73,398 to 15,259 |
| 128 | 11,879 | **4,386** | 24, 7, 7 | 22,097 to 15,168 |
| 64 | 3,728 | **1,653** | 17, 21, 0 | 11,884 to 9,720 |
| 32 | 1,653 | **1,048** | 13, 25, 0 | 9,560 to 8,901 |
| 16 | 333 | **233** | 8, 30, 0 | 1,153 to 1,008 |

Further off: `T4` by a pixel on the iPhone, and at 128 `Q2` by 6, `P04`, `P05` and `P08` by 2, `P00`, `Q0` and `S10` by 1. The older open icons and the surveyed documents with a blur, 106, are in the figures of the commit. Of all 144 the iPhone's images went from 1,911,792 to 358,225, with 335 images closer, 75 the same and 22 further: `U20311x05` by 48, the others by 9 and less.

The rules were written and the hashes of our images of the second half (`blur-drawn.tsv`) pushed before Xcode's were opened.

**Untouched**: the second half's 56 icons, opened once after ce0fc01c was pushed.

*The blur* holds. Its 38 icons, pixels off by more than a level (before: main at 8c5842cf):

| image | main | this | closer, same, further |
|---|---|---|---|
| iPhone, Any | 486,277 | **17,295** | 34, 4, 0 |
| Dark | 470,506 | **11,159** | 35, 3, 0 |
| Tintable | 503,962 | **10,460** | 34, 4, 0 |
| macOS, 1,024 (the same at 2x) | 295,441 | **12,064** | 33, 5, 0 |
| 512 | 74,656 | **2,026** | 33, 5, 0 |
| 256 | 40,761 | **1,245** | 35, 3, 0 |
| 128 | 12,492 | **4,884** | 27, 6, 5 |
| 64 | 3,785 | **1,678** | 15, 21, 2 |
| 32 | 1,553 | **939** | 13, 23, 2 |
| 16 | 334 | **232** | 8, 30, 0 |

Further off, at 128: `Q2` by 16 pixels, `P02` by 4, `S01`, `S09` and `T3` by 1; at 64 `Q1` and `S08` by 2; at 32 `P11` and `S02` by 1.

`T6` on macOS is the one that stands out at 1,024, 1,348 pixels: its copy is 1.246 times smaller. So that is as little understood as in the first half. `R2` has its band at 128 and less again.

*The lowest layer's bound* holds. Each of the fourteen sheets was drawn both ways, and the nearer one is what the rule says for all of them:

| sheet | width and height together | sheets | came last | by its height |
|---|---|---|---|---|
| 1,280 | 924 (462x462) | 2 | 2 | 0 |
| | 928 to 950 | 6 | 0 | 6 |
| 1,024 | 758 to 775 | 6 | 0 | 6 |

By the area (213,907 and 144,981) four of them would have been on the wrong side: 388x550 and 544x392 on 1,280, 379x379 and 338x424 on 1,024. Nothing here tells width and height together from the diagonal. What is left of the ranges: 924 to 926 on 1,280, 755 to 758 on 1,024.

Pixels off by more than a level, main and with the rules: `BP` on the iPhone 1,827 to 1,609 (2 closer, 6 the same), `BM` on macOS at 1,024 the same 999, `BP` there 2,155 to 1,651 (6 closer, 2 the same); nothing further off in any image. Main's bound, an eighth of the sheet, is already on the right side for most of them.

*Under twelve small ones* (`C`) the layers above the lowest are again where they are with the lowest last, in the four of eight images where the two ways differ.

## Light layers in Dark, and pictures larger than the icon (2027-01-01)

The records beside the images (stacks, groups, colours, gradients and layers) of every open icon that Xcode has compiled, 1,943 catalogs, were compared with ours; 31 of them this actool refuses, and for four the icon's files aren't there any more. On the iPhone three things differ, all stored without a warning:

- **A light layer in a group whose opacity is given for Dark** keeps its own colour in Xcode's catalog, as it does in its image. Ours drew it so, but stored the icon's fill. All eight of our own icons with such a layer show it, and one surveyed document, where the names of the colours after it differ too.
  `O00` and `O02` are the same but for an opacity of 1 given for Dark. The note above on `U86311x15` said that Xcode's catalog has the icon's fill there. It doesn't; that was read wrongly. Catalog and drawing now go by one rule (`takes_icons_fill`), and all nine are as Xcode's.
- **A light layer of one surveyed document** keeps its colour as well, and none of the known reasons is there. Its fill is given as `automatic` for Dark and so is a blend mode, `normal`; its icon's fill is written as `system-light`, and its group blurs. Our image of it in Dark is off by more than a level in 71,330 pixels. `Kwd` has the
  `automatic` and does take the icon's fill. None of our icons with a light layer has a blend mode given for Dark, or the fill written as `system-light`.
- **A PNG of 2,048 by 2,048 pixels** (`P12`) is stored as one of 1,024 by 1,024. It is the only PNG larger than the icon that we have.

Written down before Xcode draws `icon-strokes/darkfill.py` (its list, `darkfill.tsv`, is pushed first; `first` is to learn from, `second` stays closed until the rules and our images' hashes are pushed). 71 icons, 21 of them for macOS too:

- *S, Y, E: light layers in Dark.* Expected: a layer that is given a blend mode for Dark, whichever, keeps its colour, as with an opacity; so does one in a group that is given one. An icon's fill written as `system-light` is as one left to Xcode, and the blur doesn't count. Then `S1`, `S2`, `S4`, `Y1`, `Y2`, `Y4`, `E0`, `E3` and `E9` keep their
  own colours and `S0`, `S3`, `Y0`, `Y3` and the other `E` take the icon's.
- *G: pictures.* Expected: one that is wider or higher than 1,024 pixels is made smaller until its longer side is 1,024, whatever its place and scale, and the image is drawn from the smaller one.
- *K and H* mix the same things at random.

### Light layers in Dark

What the first part shows, compiled by Xcode 27.2 (27B52) on macOS 27.0.1 (26A434): all 32 icons are as expected.

- A light layer keeps its colour in Dark when a blend mode is given for Dark, to it or to its group, whether or not that is another one than in Any (`S1`, `S4`, `Y1`, `Y4`, `E0`, `E3`, `E9`, `Ea`), as with an opacity (`S2`, `Y2`).
- It takes the icon's fill with a fill of `automatic` (`S3`, `Y3`, `Eb`), a blend mode for all appearances (`E1`) or for Tintable (`E2`), `hidden` or `glass` given for Dark (`E4`, `E5`), with and without a blur, and whether the icon's fill is a colour, written as `system-light`, or given so beside an
  `automatic` one for Dark (`E6`, `E7`).

With that the records of all 32 are Xcode's, and those of the surveyed document too, whose Dark image goes from 71,330 pixels off by more than a level to 866. Our records and images of `K`, the second part's 18 icons that mix these settings, are in `darkfill-drawn.tsv`, pushed before Xcode's were opened.

**Untouched**: `K`, opened once after b9b431e9 was pushed. The records of all 18 icons are Xcode's, byte for byte; before this rule (at 8ff8d56d) those of 5 were. Pixels off by more than a level in their images, before and with the rule: Dark 1,118,353 to **1,701**, Any 3,923 and Tintable 1,586 as before. The pictures `H` stay closed.

What is left in Dark is mostly along the outermost rows and columns of circles that take the icon's fill: there Xcode covers the pixels more than we do (`S0n`, the top row of a circle: up to 25 levels, 62 pixels). Without a fill the same circle is right. It may be what is open of rounded rectangles in a layer with a fill, which are covered once or twice.

### Pictures larger than the icon

**The second run** (47 pictures, `sizes.py`, and noise of our own through public functions: `scale.swift`, `thumb-noise.swift`, `vimage-halves.swift`, `thumb-kinds.swift`; Xcode 27.2 27B52, macOS 27.0.1 26A434, a virtual Apple M5 Ultra; only records and pixels came back) settles how a picture larger than the icon is stored. It is, pixel for pixel, what
ImageIO's `CGImageSourceCreateThumbnailAtIndex` returns (`kCGImageSourceCreateThumbnailFromImageAlways`) for a longer side that goes by the width. On the iPhone and on macOS alike; the layer's place and scale don't matter; record 0x3e9, the whole image as one slice, keeps the file's own size. The icon's own image is drawn from the file, not from the smaller picture (**corrected on 2027-01-01**: this said the opposite, and the code pushed with the hashes below drew it so; see the untouched pictures).

- *Size.* If the width is more than 1,024 it is brought to that, else the height if that is. Xcode names the longer side of what it wants, cut to a whole number: 1,600x2,400 gives 1,024x1,536, 1,025x1,100 gives 1,023x1,098 (1,100 · 1,024/1,025 = 1,098.9), and 1,700 square 1,023 square (1,700 · (1,024/1,700) is just below 1,024 in double precision). The
  other side is rounded to the nearest, half a pixel (2,048x1,025) to 512. Before, this section said that the longer side is brought to 1,024: the first pictures were no higher than wide.
- *Halves.* While half of the longer side is still more than asked for, both sides are halved, cut to whole numbers. The sweep over every width shows it at 2,050 pixels. What `vImageScale_ARGB8888` returns with `kvImageHighQualityResampling` is the same: Lanczos' kernel of five lobes, first down the columns, then along the rows, each rounded to 8 bits. A
  pixel's middle is taken in 1/32 of a source pixel, and the weights are whole numbers out of 16,384: to each a small number is added before it is cut, found by halving the range from 0 to 1 until the sum is at most one off; the largest weight takes that one. This came from solving for the whole-number weights of 148 phases of five widths, 32 rows of noise
  each: it gives all 148. The order of the steps decides a weight for a few odd widths (see the untouched pictures).
- *In strips.* Pixels near every 128th row of a half were off at first. The thumbnail function halves 256 rows at a time, each strip by itself, as if it were the whole picture, and leaves out an odd last row.
- *Kinds.* The opacity of an RGBA picture is halved beside colours that aren't multiplied by it yet. Grey with opacity has a kernel of three lobes.
- *The rest* goes as icon files do (`image::resize`), with one thing added: which of two equally near rows or columns is taken whole (corrected at the end: "A line exactly between two"). The step between two is added up in double precision, for columns two at a time, and the first of two is taken unless that sum is past the middle: eight sizes by rows and three by columns. For columns that is thin evidence.
- *Where less than 1/200 is left* (1,025 to 1,029 pixels for 1,024; also after a half), each pixel is two neighbours mixed, first down the columns, then along the rows: the place between them in eighths gives the farther one's share, 0, 1/16, 1/8, 1/4, 1/2 and back, and both parts are cut to whole numbers, `a - (a >> n) + (b >> n)`.
- *Grey* (without opacity): the last three pixels of the last row are all the one before them. It looks like an oversight in the function, and Xcode's records have it.

| compared | the same |
|---|---|
| halves of plain noise, seven sizes, `vImageScale_ARGB8888` | 6, and all but one row of 2,055x1,031 (which the thumbnail function never asks for: its strips are even) |
| plain noise, 11 sizes, the thumbnail function | 11, every pixel |
| noise in grey, with opacity and both, 1,027x1,000, 1,500x1,400 and 2,601x2,500 | 12, every pixel |
| the 47 pictures of `sizes.py`, Xcode's records | 47, byte for byte |

These all were to learn from. The hashes of our records and images for the pictures `H` of the first list are in `sizes-drawn.tsv`, pushed with the rule (6bb0a5c4) and before Xcode's were opened.

**Untouched**: `H`, eight icons with a larger picture, opened once.

- *Records*: 7 of 8 are Xcode's, byte for byte, on the iPhone. `H3`, a picture of 2,393 by 2,393, has 68 pixels off by one level. On macOS it is the same 7 of 8, compared record by record; the hashes pushed for macOS were of a build that left the images out, so they can't be compared.
- *Images*: with the code as it was pushed they were far off, 830,083 pixels by more than a level in Any over 7 of the icons. It drew them from the smaller picture. The open pictures show the mistake as well (`G0`: 89,168 pixels, and none when drawn from the file); their images hadn't been compared before the rule was pushed, only their records. Drawn from the file, as before
  this change, `H0`, `H1` and `H4` have at most 2 pixels off by more than a level in any image, `H6` at most 22, `H3` none in Any and 9,844 in Dark, `H7` 9,759 in Dark and none elsewhere, `H2` and `H5` between 2,530 and 5,994 in each. Those are the same pixels as without this change, and there is no rule for them here.

*The weights of `H3`.* One weight of 2,393 pixels lies 0.00012 from where it would be cut to another whole number, so the order of the steps in single precision decides it. 2,940 orders were tried on everything measured (the 148 phases, the noise of 2,055, 2,601 and 4,099 pixels, and the pictures of 2,241, 2,399 and 2,393): 60 give all of it, and among them
is the plainest, which is used: the two sines, each divided by its argument, multiplied and summed in single precision, and each weight's share of 16,384 taken in double precision. With it all 105 catalogs with these pictures and the Dark icons of this section have Xcode's records. **No untouched picture confirms this order**: `H3` was used to
find it. Of 40 odd widths up to 8,191 taken at random, the 60 orders disagree on 8, so an odd width that is halved is warned of until fresh ones are measured. Even widths don't come near.

Golden cases: `dark-group-opacity`, `dark-group-blend` and `png-larger`, three of these icons with the digests of what Xcode made of them. The code before this section gets none of them right.

Not measured, or too little, and so warned of (refused with `strict_actool_vector`): an odd width that is halved (one level in single pixels), columns that lie between two of the source's, whatever the width (for most none or one, for a few 7, for 1,388 pixels 73), a size of an odd number and a half, grey pictures whose stored width leaves 1 or 2 when divided by 4, proportions where one side is mixed and the other filtered, and PNGs with a palette or a transparent colour. (Layers of 16 bits are refused, whatever their size.)

**The next run**, written down before it: `pictures.py` draws 72 pictures of plain noise for what is warned of (32 to learn from, 40 to stay closed until the rules and our hashes are pushed; the list is `pictures.txt`). All go through the thumbnail function (`thumb-files.swift`), and ten of each half are also the only layer of an icon for Xcode, to see that it does
the same with these kinds. Expected:

- *W*, odd widths that are halved: the plainest order holds. Eight widths in each half are chosen because the 60 orders disagree there; the second half has eight more at random.
- *T*, columns between two of the source's: the first of the two, unless two steps added up at a time are past the middle.
- *G*, grey: the last three pixels of the last row are all the one before them, whatever the width.
- *S*, a size of an odd number and a half: to the even number.
- *M*, one side mixed and the other filtered: no expectation.
- *P*, a palette: as the same picture in RGB, or RGBA with opacities. *Pt* and *Pg*, a transparent colour: as RGBA and grey with opacity.

### What the open half shows (2027-01-01)

Drawn once by the same Mac (macOS 27.0.1 26A434, a virtual Apple M5 Ultra, Xcode 27.2 27B52). With the code of before, 16 of the 32 open pictures were right in every pixel. The misses fall into groups, each with one cause. **Some of what is said above about pictures larger than the icon is corrected here:**

- *Which of two equally near columns is taken* (`T`, 83 columns of five widths): as for rows (the last word is "A line exactly between two", at the end). The step is added up one by one in double precision, and the first is taken unless the sum is past the middle. The rule above, two steps at a time, came from three columns and was wrong. That also concerns a PNG layer as it is drawn, and app icons made from one image.
- *A half again of a half* isn't one (`W5625`, `W5761`, `W6285`, `W7675`; from 4,100 pixels on for 1,024): the picture is made four times smaller at once, with the same kernel, a pixel's middle taken in 1/16 and not 1/32, in the same strips of 256 rows. Eight times smaller isn't measured.
- *The order of the steps* (`W2139`, `W2287`): the weights of three phases were read from the pixels; each is one unit from ours, and with these right no pixel is off. The family of orders was then widened to 40,320. 376 of them give all 375 sets of weights that are known, and have in common that a distance is the place times 1/scale in single precision, and that the
  kernel is one fraction. Used is the formula as one writes it down, `a · sin(πx) · sin(πx/a) / (πx) / (πx)`, from left to right in single precision. Of 72 odd widths at random the 376 disagree on 10.
- *Each side goes for itself* (`M`): one that keeps 199/200 of its length or more is mixed from two neighbours, the other filtered; filtering comes first, across and then down, then mixing, down and then across.
- *A palette without opacities* is never halved (`P2300`), only filtered. With opacities it is as RGBA (`Pa`), and so is RGB with a transparent colour (`Pt`). Grey with a transparent colour (`Pg`) goes as grey with opacity does: three lobes, and its last pixels are its own.
- *Grey*: the last three pixels are the one before them whatever the width. *A size of half a pixel* goes to the even number.

With this all 32 are right in every pixel, and the 23 pictures of noise of the first run as well.

**The ten icons** through Xcode have the same pixels as the function's, so their records are byte-identical, but for `Pg1500`: its grey is one level darker in 10,298 of 209,920 pixels, always for the same pairs of grey and opacity (1,912 of 30,169). Unmultiplying and multiplying again, with any one rounding we tried, gives at most 28,799 of them. Warned of, for grey PNGs with opacity of any size.

**Their images** are exact in Any and Tintable. In Dark the seven without transparency are off along the icon's edge, by up to 37 levels: we draw the edge's light line over them, as Xcode does over `P08` and `P09`, but not over these, nor over `G9`, `Ga`, `H3` and `H7`. `Pa1500`, whose pixels all have an opacity of their own, has 85 pixels off in Dark by two levels at most, the other two none. A rule that took glass and highlight for the cause was tried here and is wrong: see "The line under a picture" below. So nothing is changed yet, and the
case is warned of: a PNG layer without transparency, larger than the icon, over a background dark enough for the line.

A picture so flat that no row or column would be left (5,000 by 3, 2,050 by 1) is refused.

The hashes of our results for the kept half are in `pictures-drawn.tsv`, pushed with the rules and before it is opened.

### What the kept half shows (2027-01-01)

Opened once, after the rules and the hashes of `pictures-drawn.tsv` were pushed (rules `2d8d4346` and `1fdabaa2`, hashes `f00e7cb1`, pushed as `4a66d10d`; the branch was rebased afterwards).

| 40 pictures, by the function | right in every pixel |
|---|---|
| the code before this section | 21 |
| the rules as frozen | 36 |

18 are closer, 21 as they were, and one is further off: `W2519`, which was right and had 77 pixels off by one level. The other three that are wrong: `W2617` (61 pixels by one level, as before), `W4917` (117,286 pixels before, 105 by one level now) and `P2420` (130,020 before, one row of 1,016 pixels by up to 8 levels now).
Of the ten icons eight have byte-identical records, `W2519` and `Pg1410`, the grey warned of, don't. Their images are exact in Any and Tintable. In Dark the seven without transparency are off by more than a level in 1,193 to 9,843 pixels along the icon's edge, by up to 37 levels, for the line above, `Pa1410`, whose pixels have opacities of their own, in 89 by two levels at most, and the other two are exact.

**Looked at afterwards:**

- *The order of the steps.* `W2519` and `W2617` are each wrong in one set of weights, by one unit in two weights, and each time the 376 orders left above disagree. Of the 376 orders 4 are left that give both, all with a distance whose second product isn't rounded before it is taken off, as a processor's fused multiply-subtract does it. With that 790 of the 791 sets of weights known from both halves come out, from which it was learned; `W4917`'s phase 28/32 doesn't, by one unit in two weights. **It is wrong all the same: 26 further widths, below, speak against it, and the code stays with the order as frozen.** The scale itself isn't it: of its neighbours only the nearest number to to/from gives every other width. Other orders of summing, and going on with the search for the addend until the weights sum up exactly, are wrong for hundreds of others. So a width that isn't a multiple of 2 or 4, whichever it is divided by, is warned of.
- *A row exactly in the middle* (solved later: "A line exactly between two"). Row 63 of `P2420`, brought from 300 rows to 127, has its middle at 149.5 and the steps add up to exactly that. Xcode takes the second of the two rows, where it took the first in the three other sizes with such a place (row 1, 3 and 5 of 511 to 341, row 13 of 260 to 183, a column of 1,388 to 1,023). All 403 other middles go by the sum, as we have it. Starting the sum elsewhere, or anew every some rows, either breaks others or
  is one arbitrary number among hundreds tried, so there is no rule and a warning. No side brought to 1,024 has such a place, and about 1.5% of random shorter sides do. Pictures are also brought to another size so where they are drawn for macOS, whose warning names PNG layers already; of the sizes of app icons only 55 pixels has such a place.

With the code as it is 68 of the 72 pictures are right in every pixel, and the other four are warned of.

### What 26 further widths and 24 icons say (2027-01-01)

A later run of the same Mac had 26 odd widths that were opened once, after the rules and the hashes of our results for them were pushed. 20 were picked because the orders of steps that had been tried disagree there, 6 at random.

| right in every pixel | of the 20 picked | of the 6 at random | all 26 |
|---|---|---|---|
| the code before this section | 8 | 1 | 9 |
| the rules as frozen for the first kept half | 16 | 4 | 20 |
| the distance rounded once, learned from that half | 8 | 4 | 12 |

So the rule learned afterwards is worse than none and is taken out. With the frozen rules five widths (`W2827`, `W3441`, `W3603`, `W7159`, `W2323`) are off by one level in 44 to 137 pixels, and `W6353` in one row, which lies exactly between two, by up to 6 levels. Another 15 widths, picked because a weight lies within two last places of a whole number, are all right with them, and 12 with the other rule.

**The frozen order isn't the whole of Xcode's either.** Of 42 odd widths that it was not learned from, the 16 of the first kept half and these 26, 33 are right, 8 are off by one level in some columns, and one in that row. All of these are warned of.

**The sine.** What a weight rounds to can hang on the last place of a sine in single precision, and the C library's differs from one to the next: of 20,806 numbers that the weights of 16 of our widths take, glibc 2.39's `sinf` gives another last place than the sine rounded once for 311. The code now calculates it in double precision and rounds once, which is right for all 20,806 and doesn't depend on the library. Of the 1,683 sets of weights known from our pictures one more is right with that
(1,675, before 1,674) and none that was is wrong; of the 127 pictures above only `W2323` changes, from 137 pixels off by one level to 66. `data/sines.txt` has 400 of these numbers, the 311 among them, with their sines from a calculation to 50 digits.

**The line under a picture.** 24 icons of that run have the same picture of exactly 1,024 by 1,024, without transparency, in all combinations of glass, highlight, shadow and lighting of the group. In Dark the light line is visible over it in all 24, as we draw it. The rule tried above, that it is only with glass and a highlight, was wrong for 18 of them, by up to 32 levels in 10,205 pixels, and is taken out.
Every picture so far that hides the line is longer than 1,024 on one side, and every one that doesn't is exactly 1,024 by 1,024. Whether the size is the cause, or that such a picture is made smaller or covers the edge otherwise, isn't known; none of the larger ones without transparency has both glass and a highlight.

### A line exactly between two (2027-01-01)

What `image::resize` does takes the nearest of the source's rows or columns whole, whatever the kernel gives for its distance. Where a line lies exactly between two, that has to be decided, and until now the code went by the sum of the steps alone and took the first where the sum is exactly in the middle. That was wrong for 9 of the 14 open pictures `V` of `rounding.py`, each in the rows that lie so.

What is known: 342 places between two, in 51 pairs of sizes, of which 194 in 19 pairs have a sum that is exactly in the middle. They were read from the pixels of earlier runs and of those 14 pictures. One sequence of steps in double precision gives all of them:

1. the scale is `(to - 1) / (from - 1)`, and the step 1 divided by it;
2. a line's place is the step added up from 0;
3. the first pixel in reach is the place less two steps, rounded up, and its distance is their difference times the scale;
4. each further pixel's distance is the one before plus the scale;
5. the pixel with the least distance counts whole. Where two are the same, neither does, and both keep what the kernel gives (5 places of 2 sizes).

6,600 such sequences were compared: other reaches, the distances from the other end, multiplied or divided. With this step 8 of them give all places, which differ only in how the first pixel in reach is written down; 83 more miss one or two. With the sizes divided the other way round for the step none gives all. So most of it hangs on few places, and since so many were tried on the same ones, only pictures that took no part can confirm it.

With it all 14 open pictures are right in every pixel (5 before), and the 15 open ones of other kinds stay so. Whether the weights are made from the added distances or from new ones makes no difference in 300,000 lines of random sizes.

**Not known:** the weights are rounded, and what they leave of 16,384 goes to the nearest. Where two are the same and something is left (329 of 10.8 million lines of random sizes, always 2 of 16,384), which of them takes it isn't measured. A PNG layer with such a line is still warned of.

The ten closed pictures `V` were opened once, after this rule and the hashes of our results (`between-drawn.tsv`) were pushed as `b7d767f1`:

| ten closed pictures | right in every pixel |
|---|---|
| the code before pull request 776 | 1 |
| with it | 2 |
| with this rule | 9 |

Every line exactly between two is taken as the rule says. The tenth, `V3968x292`, is off by one level in 10 pixels (456 before), all in row 37, which is such a line with two the same and a rest of 4: the case said above not to be known.

*Looked at afterwards:* with half of the rest for each of the two that row is right in all its pixels; with all of it for the first or for the second 10 are wrong, with none 81. That is what the code does now. It is one row of one picture, so the warning stays until a picture that took no part shows it too.

Eight more pictures ask just that (`between.py`, picked by seed out of 172 pairs of heights with such a row, all closed; our hashes in `rest-of-two-drawn.tsv`). If the first of the two took all of the rest, 9 to 53 pixels of each would be otherwise. They decide together: all eight right, and the warning goes; any that isn't, and it stays.

**The eight were opened once** on 2027-01-01, after the code and our hashes had been pushed: all eight are right in every pixel. Without the halves each is off by one level in 9 to 53 pixels, and the code of pull request 776 has each off in 1,021 to 5,118, by up to 21 levels. So the warning goes for rows. Columns are made smaller by the same code, but none of our pictures has such a column: no width that is brought to 1,024 does, only the shorter side of a tall picture can. For those it stays.

### Rounded rectangles alone in a layer with a fill of its own: once or twice (2027-01-01)

Such a rectangle covers its edge once or twice, and until now the code went by whether its sides are numbers of single precision, with a warning. What decides is found for one that is neither moved nor scaled, on the iPhone.

Learned from 68 sheets, 1,176 rectangles, 1,023 of them different with what decides: box by box the image nearer to Xcode's of one drawn once and one drawn twice, none unclear. 343 are covered twice. The code before this section has them all once.

- *What gave it away.* Of 20 widths with everything else the same a few didn't do as their neighbours. They are just those whose radius, divided by the width and multiplied by it again in single precision, isn't itself. The heights with twice had been known to be those where the same with the height comes out higher. So the radii are kept as parts of the width and of the height, and the two can come back different.
- *The rule.* In single precision, `rx = r / w * w`, `ry = r / h * h`, `q = rx / ry`. The near side and the width are each multiplied by `q` and then by `1 / q`, as if the corners were made round by a scale and that undone. Then, counted from the first whole pixel of all of the group's layers, the near side and the width so changed are added up. Where that lies past the sum of the near side and the width as they were, the rectangle is covered twice. It is as if it were masked by its own bounds where it isn't within them.
- *It fits* all 1,176. With the same counted from the canvas's corner 65 are wrong, from the group's own side and not its pixel 4, with the product and the difference rounded once 21. The height never decides but by `ry`, and neither do the rows.

Before it was found, 1.6 million short expressions had been tried by a program on 30 of these rectangles, and 400,000 more, compared with each other in pairs, on up to 737. None of them was right for all. The rule was then put together by hand from what the nearest ones had in common, on these very rectangles. So again only untouched pictures count.

**Not known:** rectangles that are moved or scaled, with two different radii, and macOS's canvases (at 28 to 824 pixels the 81 that were looked at are all covered once, which the rule counted from their own pixel gets wrong for one design). They are drawn as before.

**Kept closed for it:** the six sheets `KR` of `rounding.py` and the ten sheets `R` of `twenty.py`, 20 random rectangles each. A script had scored main's images of the ten against Xcode's when they were drawn; the numbers were not read, and nothing here was learned from them. The hashes of our images are in `outgrown-drawn.tsv`. So is the rule's answer for each of the 320: 35 twice, 285 once. They decide together. All 320 as said, and the warning goes for the kind they are (neither moved nor scaled, on the iPhone); any that isn't, and it stays for all.

**Opened once**, after the rule (`e9aa3a8c`), our hashes and those answers were pushed (`29cfa118`, both on the branch `icon-round-twice-first`): 308 of 320 as said, 12 not. Xcode covers 45 twice; the answers had 34 of them, and 1 that isn't. So the measure written down before wasn't met, and the warning stays for all.

Split by kind, which was looked at only after they were open. The code's limit to the first kind was there before:

| kind | rectangles | as said | twice in Xcode's |
|---|---|---|---|
| numbers of single precision, one radius: where the code uses the rule | 238 | 238 | 33 |
| a radius of more than half the width, so two different ones | 2 | 0 | 1 |
| numbers with three decimals, which single precision doesn't hold | 80 | 70 | 11 |

The answers for the last two kinds are the formula's, which the code doesn't use there. That they were written down as the rule's was a mistake. The code draws the 80 as before this section, all of them twice, and that is further off than the warning had said: up to 6,742 pixels by more than a level in one image, and up to 57 levels (59 in the open sheets `K`). Of 49 sheets of other kinds, drawn since (`outgrown.py`), a scaled one has 7,339 such pixels and a moved one 69 levels. The warning says that much.

Pixels of the three looks together, before and with the rule:

| sheets | off | by more than a level | closer, same, further |
|---|---|---|---|
| 19 open ones `K` | 336,267 to 154,010 | 198,614 to 14,020 | 19, 0, 0 |
| 6 closed ones `KR` | 65,642 to 39,870 | 30,032 to 4,331 | 6, 0, 0 |
| 10 closed ones `R` | 152,926 to 150,299 | 80,732 to 78,118 | 2, 8, 0 |

Of the eight sheets that stay as they were, four hold no rectangle that Xcode covers twice, and four the numbers with three decimals. All sheets hold nothing but such rectangles, each in a layer of its own. What the count begins from in a group with other shapes too isn't measured, one more reason for the warning.

#### Numbers that single precision doesn't hold (learned only, 2027-01-01)

Of the 80 such rectangles of `R6` to `R9`, all open now, Xcode covers 11 twice. In 10 of them the corners' radii aren't needed to tell. What they share is that their far side, across or down, rounded to single precision lies past the near side and the size rounded each by itself and added up.

So the rule above becomes one for both kinds: the far side is counted from the group's first pixel and then rounded, the size is that less the near side counted and rounded likewise, and that size is what goes through the corners' scale; the bounds are added up from the near side and the size as written. Down it is the same without a scale. For numbers of single precision this is the rule above, as nothing there is rounded but the scale.

It fits all 80 and the 1,414 others with one radius. The four sheets go from 107,603 pixels off to 36,259, by more than a level from 74,078 to 4,383. With the far side rounded first and then counted from the group's pixel one of the 80 is wrong, with the radii taken as parts of the rounded size two, with the rounded size from the SVG ten. About 4,000 forms were tried on these 80: 2,700 single ones, many of them comparisons of two ways to round the same side, and 1,300 pairs, one across and one down. 11 are few for that many, so this needs rectangles that took no part.

Two radii: of the two closed ones the formula with each side's own radius has one right. Not known.

**The next list** (`outgrown.py`, 49 icons, 20 rectangles each): in the closed half six sheets of numbers with three decimals at random (`PR`) and four of those that this rule says are covered twice (`PT`; by it 26 of the 120 and 65 of the 80 are). Then, half to learn from and half closed, two different radii, layers and groups moved or scaled, and groups that begin with something else than such a rectangle. Our hashes of those ten and the rule's answers are in `decimals-drawn.tsv`. All 200 of `PR` and `PT` as the rule says, and the warning goes for a group of nothing but such rectangles, unmoved and unscaled, on the iPhone. Any that isn't, and it stays.

**The ten closed sheets `PR` and `PT` were opened once**, after rule, hashes and answers were pushed (`cd614742`): 197 of 200 as the rule says, 3 not. Xcode covers 90 twice, the rule said 91. So it isn't right yet, and the warning stays. The ten sheets go from 206,513 pixels off to 90,358 with it, by more than a level from 124,893 to 11,520, and each is closer.

*Looked at afterwards:* in all three the size is a last place off. It is the far side less the near side, both counted from the group's pixel. With the near side rounded before that pixel is taken off, and not after, all 200 are right, all 80 of `R6` to `R9` and the 1,414 others: one of 96 ways to round the same steps, and the only one that gives all. The code does that now. These 200 took part in finding it, so new closed sheets have to show it.

#### Two radii, moved layers, other shapes in the group (learned only, 2027-01-01)

From the open half of that list, 22 sheets with 19 or 20 such rectangles each.

- *Two radii*, or one of more than half a side, which then counts as half of it: 100 rectangles, 24 of them twice. The rule as it stood is wrong on 13. With the scale's two factors the other way round, first by `1 / q` and then by `q`, 6 stay wrong, all of them twice where the rule says once. In those the near side, taken through the scale, comes to lie *before* the near side itself. So a rectangle is covered twice where it reaches past its bounds on either side, and not on the far one alone. That is right for all 100, and for all of the earlier ones with one radius, where the order makes no difference. With the factors as they were and both sides looked at 16 are wrong.
- *Moved layers and groups*, by whole points and by 3.5, 2.25, 7.3 and 11.6: four sheets, the very rectangles of `KW0`, and just the same 7 of 20 twice. A moved layer lies on a whole pixel, rounded down, so nothing in the sums changes. That each layer's own move counts isn't shown by them, as all layers of a sheet move alike.
- *Other shapes in the group* (`M`, seven sheets): a circle, a plain rectangle, one without a fill of its own, one without glass and a layer of two shapes all begin the group; one that is hidden doesn't. All as the rule says but one: a rectangle that begins 20.25 before the SVG's own canvas is covered twice, and by its numbers wouldn't be. It is cut off there, so it reaches past what is left of it. One is no proof, and what the icon's own canvas cuts off after a move isn't covered twice for that.
- *Scaled layers:* not known. Of about 1,500 ways to take the scale into the sums none gives the 60 open ones, and the best with an offset left free has two wrong, which so many tries would reach by chance. They are drawn as before.

The code does the first three now. Of the 22 sheets 10 are closer, 12 the same and none further: 129,225 pixels off to 105,436 in their normal look, by more than a level from 46,780 to 22,592. What is left by more than a level is for the most part in the four scaled sheets (13,298). **The closed half** of the list has sheets for them: four with two radii (`LR`), three moved and not scaled (`ZR0`, `ZR2`, `ZR4`) and seven with other shapes (`MR`). Our hashes and the rule's answers are in `others-drawn.tsv`, for the scaled `ZR1`, `ZR3` and `ZR5` the hashes alone. Of 276 rectangles the rule says 18 are covered twice: 14 in `LR`, 2 in `ZR2` and 2 in `MR`, one of these the one that begins before its canvas. So `LR` asks a good deal, the others little.

*What they decide*, written before they are opened: all 276 as the rule says, and it is taken to hold for these kinds. The warning then goes for a rounded rectangle whose numbers are ones of single precision, not scaled, on the iPhone, in a group that begins on the icon and whose layers all move alike. It stays for three decimals, for a group that begins before the icon's corner, for one cut off by its own canvas and for layers with a move of their own: whether the group's start stops at the icon's corner, and whose move counts, no sheet so far can tell. Any of the 276 that isn't as said, and the warning stays for all.

**They were opened once**, after the rule, our hashes and the answers were pushed (`9fb7ca17`). They hold 275 such rectangles, not 276 as miscounted above. **273 are as the rule says, 2 aren't, so what was written down isn't met and the warning stays for all.**

| | rectangles | as said | twice in Xcode's |
|---|---|---|---|
| two radii, `LR` | 80 | 79 | 15 |
| moved, `ZR0`, `ZR2`, `ZR4` | 60 | 59 | 3 |
| beside other shapes, `MR` | 135 | 135 | 2 |

*Looked at afterwards:* each rectangle had been read as twice where the sum of all differences about it is less with a second time. The two that aren't as said have all four sides on whole pixels, and there once and twice are nearly one picture: they differ in 6 pixels by up to 6 levels for the one (two of Xcode's are as with once, four as with twice), in a single pixel by one level for the other. So the sheets don't say how often these two are covered, but the first is like neither. Read in those pixels alone where once and twice differ, each of the other 273 whose sums were close (13) is plain, and as the rule says.

*For the next closed sheets* each rectangle is read that way, and one where the two drawings differ in fewer than 10 pixels is counted by itself, as not to be told.

**The next list** (`apart.py`, 24 icons with 20 rectangles each, 5 to learn from and 19 closed; `apart.txt` has a hash over each icon's files). This time most are picked where rules that fit everything so far don't agree, as random ones rarely ask. The closed ones, and how many of their 20 tell two rules apart:

| | what they ask | sheets | rectangles that tell |
|---|---|---|---|
| `D`, `DL` | three decimals, with one radius and with two: is the near side rounded before the group's pixel is taken off | 8 | 65 |
| `E` | two radii, or one over half a side: this rule or the one before it | 3 | 29 |
| `C` | a group that begins off the icon: does its start stop at the icon's corner | 2 | 16 |
| `V` | layers with moves of their own: does the group's first pixel on the icon count | 2 | 10 |
| `U` | ones that overhang their SVG's canvas: always twice | 2 | 17 |
| `W` | all four sides on whole pixels: what the corners are then, which isn't known | 2 | none, 5 twice by the rule |

Of the 380 closed ones the rule says 169 are covered twice. *What decides*, each kind by itself: every rectangle of a kind that can be told is as the rule says, and the warning goes for that kind, once `D` or `E`, whichever the numbers are, is right as well. One that isn't, and it stays for the kind. `W` decides nothing.

`apart-closed.tsv` has the hashes of our images of the 19 closed sheets by this rule, and its answer for each rectangle; nothing of them is drawn by Xcode yet. A rectangle is read as the closed ones before: in Any, only in the pixels where once and twice differ by more than a level, and the one that is nearer there is the answer; with fewer than ten such pixels it isn't told. The five open sheets come first. If they show a fault, the new rule, its hashes and its answers are pushed before any closed sheet is opened.

#### Icons with several groups: where the count begins (open, 2027-01-01)

The rule was compared with main over every open icon of ours that has a rounded rectangle, 914 with the Mac's, in all their images. 22 are refused by both. 30 of the iPhone's change, 29 of them closer in every image that changes, and none of the Mac's. 26 of the 30 are sheets of `outgrown.py`, from which the rule was learned or that were opened for it; of the four older ones three are closer, and **`U60917x00` is further off**: 2,959 pixels for 2,691 in Any, by more than a level 459 for 192.

It has two groups, and a rounded rectangle alone in the lower one. The rule says its edge is covered once, counted from that group's first pixel (410, 380), and Xcode covers it twice. It would say so for any start up to 43 across or up to 315 down. `U4453x00`, with four groups, has one that the rule, and main, covers twice and Xcode once; that takes a start up to 54 across, where its group begins at 390. Both would be right if the count began at **the first pixel of all that the icon shows**, and both if it began at the icon's corner. The corner is ruled out by the sheets with one group, where 28 rectangles of `KA` to `KY` tell it from the group's start, and all are as the group's start says. All our sheets for this rule had a single group, in which the group's first pixel and the icon's are the same. Of the open icons no others tell them apart, and two are too few for a rule, so the code stays as it is, and the warning with it.

`groups.py` asks: 12 icons, four to learn from and eight closed (`groups.txt`), 20 rounded rectangles each, with one group that begins 110 pixels in and others that begin 310 in. 7 to 10 in each sheet of several groups tell the group's start from the icon's, and 3 to 6 the icon's from the corner. In three sheets (`X`) the group further out is hidden; there 12 to 14 tell the corner from the group, and the last column says what it would be if the hidden one counted. `groups-answers.tsv` has what each start says of every rectangle. Nothing of it is drawn by Xcode yet.

*How they are read.* Each rectangle is drawn by us with its edge covered once and twice, and it is whichever is closer to Xcode's in its own part of the image in Any. The four open ones choose the start; it has to explain all 80 of theirs. If one does, its name is pushed, and then the eight closed ones are opened once: it is right if all 160 are as it says. If none does, the eight stay closed.

*What can't be read*, written down before Xcode draws either list. The script that reads them was tried on our own images of the 19 closed sheets of `apart.py`: of 380 rectangles it gives back 364 as the rule answers them, and for 16 our two drawings are the same in every pixel, 6 in `W1` and 10 in `W2`, whose sides all lie on whole pixels. Those 16 (and 8 of the 100 open ones, in `W0`) count as neither right nor wrong, so 364 decide there. In the sheets of `groups.py` the two drawings differ for all 240.

### Grey with opacity (2027-01-01)

What the function returns of a grey PNG with opacity, or with a transparent colour, is ours in every pixel, but Xcode stored a grey one level darker in some. `GA`, 512 by 512 and so not made smaller, has each of the 65,536 pairs of grey and opacity four times: all of them as we store them, `round(grey * opacity / 255)`. So it comes with making the picture smaller. Of the 32,294 pairs of multiplied grey and opacity in `Pg1500` and `Pg1410` 2,080 are off, always by one level down, and each pair always the same.

For one opacity the grey behaves as if divided by a factor a little too small: for 241 as 270 / 256, for 240 as 272 / 256 and never off. The factor is 255 times a whole number of 65,536ths, the one below 1 / opacity. That leaves 17 pairs, at which adding half the opacity before, and not a half at the end, decides:

    straight = ((grey * 255 + opacity / 2) * (65536 / opacity)) >> 16        (whole numbers, divisions cut short)
    stored   = round(straight * opacity / 255)

All 32,294 pairs are right with it. So Xcode takes the opacity off such a picture and multiplies it in again. `Pg1500` and `Pg1410` are now byte-identical. Colours with opacity aren't touched by it (`Pa1500`, `Pt1500`, `Pa1410`, `Pt1410`). Learned from both pictures, so that nothing untouched has confirmed it yet; a picture of colours that are all grey, with opacity, isn't measured and warned of.

### When a picture hides the line, and the last place of a weight (2027-01-01)

`icon-strokes/line.py` makes 68 icons, 36 to learn from and 32 closed, and 37 pictures of odd widths, 9 and 28; `line.txt` has the files' hashes. `sines2.swift` asks eight public functions for the sine of 163,445 and of pi times 139,807 numbers. Written before Xcode draws any:

**The line.** Two things could be the cause, as every picture that hid it so far has both: its file is longer than 1,024 on a side, so that it is made smaller to be stored (A), or it reaches past the icon's edge (B). What each says of these icons:

| | picture | A, larger file | B, reaches past the edge |
|---|---|---|---|
| `P1`-`P5` | 1,024, moved | visible | hidden where it is moved past the edge |
| `Q1`, `Q3`, `Q4` | 1,024, scaled by more than 1 | visible | hidden |
| `Q2`, `Q5`, `S1`, `S2`, `S7`, `S8` | 1,024 scaled down, or less than 1,024 | visible | visible |
| `S3`-`S6`, `S9`, `Sa` | over 1,024 on a side | hidden | hidden |
| `U1`, `U5` | smaller, scaled past the icon | visible | hidden |
| `U4` | smaller, scaled to 1,024 | visible | visible |
| `U2`, `U3`, `U7` | larger, scaled to 1,024 or below | hidden | visible |
| `U6`, `U8` | larger, scaled, and past the icon (by 0.03 and 238) | hidden | hidden |
| `G0`-`G8` | larger, with glass, highlight or both | hidden | hidden |

If glass and a highlight together matter after all, `G3`-`G6` are visible. `K` says whether the kind of file counts: a cause in how it is stored would part RGBA without a clear pixel from RGB. `N` says whether it goes by layer or by icon. My guess is A.

**Grey.** `H4` (grey with opacity) and `H5` (a transparent grey), both closed, are as the rule above says; the hashes of the pixels we store are
`H4 96ac7850fb300410076b75479c3f4f63ad9f6091cc551ceb6bd0723968502568`
`H5 f82a47c7a40a5238662b63134f7c3edc09f873ab56dbf3495aeb2562cb0b8521`.
`H1` to `H3` and the closed `H6` and `H7` are grey in RGBA and in a palette. Whether these go the same way is open: if Xcode decides by the file, they don't, if by the pixels, they do. My guess is by the pixels, as it stores them in grey.

**They were opened once** on 2027-01-01, after the rule and those hashes had been pushed (`25d0a1c6`; its commits are on this branch rebased). `H4` and `H5` are Xcode's in every record, with the hashes above; without the rule neither is. `H1` to `H3`, `H6` and `H7` are Xcode's too, and the rule doesn't touch them. So it goes by the kind of file, not by its pixels: my guess was wrong, and the warning about RGBA pictures that are all grey goes too.

**The weights.** All 1,683 known sets come out for some number that is added before they are cut, so the search for it and the kernel are right, and only last places are open. Of 524,160 orders of steps tried 294 miss at most 6 sets, the best of them 4, and not the same ones; all take the distance as (pixel - place) times the scale and multiply a weight by 16,384 over the sum, added from left to right. They disagree for 367 of 2,994 odd widths not drawn yet. Which one it is may hang on the function the sine comes from, so these are asked for the numbers themselves.

*What decides:* one order, chosen with the 1,683 sets and the 9 open widths alone and written down with the hashes of its results before the 28 closed ones are opened: 18 of the 27 where the 294 disagree the most, and 10 at random. It is Xcode's if all 28 are right. If any is wrong it isn't, and it replaces the order in the code only if it is right for more of the 28 and for none of the 10 at random worse. No row of these pictures lies exactly between two.

### What hides the line along a dark icon's edge (2027-01-01)

With the 36 open icons of `line.py` neither of the two guesses above holds. The icon with a picture of 1,024 by 1,024 that is moved by 40 has no line on the three sides the picture covers, so it isn't the larger file (A). And of two icons whose group holds a picture of 1,024 and one of 1,300, both have the line, whichever lies above, so it isn't only what reaches past the edge (B). What all 36 have in common:

**A picture hides the line where it is the only layer of its group and reaches past the icon's edge on any side, from the whole pixel it is drawn at. Then it hides it wherever it covers it, on the sides it doesn't reach past as well.** Any other picture leaves the line visible over it. `P2`, moved by 0.25, is drawn at 0 and leaves it; `U4`, 1,000 pixels at a scale of 1.024, is a hair more than 1,024 in single precision and hides it. See-through pixels have no part in it: with one pixel of 254 the picture of 1,024 leaves the line and that of 1,025 hides it, as those without.

| 36 open icons, in Dark | icons with the line wrong | pixels off by more than a level |
|---|---|---|
| before: pictures without transparency never hide it, others do | 21 | 244,456 |
| the rule | 0 | 49,645 |
| the same without "the only layer" | 2 (`N1`, `N2`) | 69,295 |
| the same, but pictures with transparency always hide it | 1 (`Kb1024`) | 59,490 |

What is left is in Any as well and has nothing to do with the line: scaled pictures are off by two levels (`Q1`, `Q3`, `U1`, `U3`, `U4`) and by up to 74 in `Q2`, and 35 pixels of `H1` and `H2` by two. Shapes hide the line as before; that isn't asked here.

The 197 older open icons with pictures took no part in finding it, but they were open and most ask the same thing. In Dark 66 of them change, all closer, 65 of these to exact, from 527,442 pixels off by more than a level to 7,445. Any and Tintable don't change.

"The only layer" hangs on two icons. Whether hidden layers, ones of opacity 0 and ones off the icon count, what shapes do beside a picture, and a group that is scaled, `past.py` asks (52 icons, 22 to learn from and 30 closed, `past.txt`); nothing of it is drawn yet.

**The closed icons for the rule** are the 28 of `line.py` that were kept and nine of `rounding.py`, whose pictures are all of 1,024 by 1,024. `line-past.tsv` has the hashes of our images and what the rule says of each, group by group. An icon is right if fewer than 1,000 pixels within 12 of its edge are off by more than a level in Dark; with the line wrong it is 3,312 or more in the open ones, with it right 568 or fewer. All 37 right, and the code's warning about the line goes for icons whose groups have one layer each. Any that isn't, and it stays for all.

**They were opened once**, after the rule, our hashes and what it says were pushed (`991cb4d6`): **36 of 37 right by that measure, one not, so the warning stays.** 28 of the 37 are exact in Dark, among them all of `G`, `K`, `N`, `P` and `S`.

*Looked at afterwards:* the one is `U6`, a picture of 1,500 at a scale of 0.6827. In Dark 2,819 pixels near its edge are off by more than a level, and in Any, where no icon of these has the line, 2,863 are. So it isn't the line that is wrong there but the picture itself, by up to 182 levels in Any: our way of making a picture smaller misses some scales, as it does for `Q2` (0.9, by up to 72). The measure didn't tell the two apart. For the next closed icons it is taken against Any: the line is right if Dark has fewer than 1,000 pixels within 12 of the edge off by more than a level that aren't off in Any.

**The next closed icons** are the 30 of `past.py`. `line-past-2.tsv` has the hashes of our images by this rule and what it says of each, group by group; nothing of them is drawn by Xcode yet. They are read like this, by the measure the last ones lacked: in Dark, the pixels within 12 of the icon's edge that are off by more than a level and aren't off by more than a level in Any. Fewer than 1,000, and the line is right. The icons' shapes, scales and opacities can be off for reasons of their own, so the count in Any is given beside it.

The 22 open ones of `past.py` come first. If they show that the rule is wrong, for hidden layers, ones of opacity 0 or ones off the icon, say, the new rule and new hashes are pushed before any of the 30 is opened, and the 30 count for that rule alone. All 30 right, and the warning goes for what they hold. Any that isn't, and it stays.
