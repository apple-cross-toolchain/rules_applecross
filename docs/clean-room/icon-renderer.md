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
   A = 0.18/0.05 below);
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
