# The 2D drawing services' requests and answers (C interface, since ABI 1.3)

The synchronous 2D services of `libcodebrix_hmd.so` take a request and give an answer as plain little-endian
bytes. The managed side writes and reads them in
`src/CodeBrix.WebGpu.VR.Core/Animation/Native/Linked/` (`RecordWriter`, `RecordReader`, `LinkedDrawingNative`,
`NativeDocuments`); the native side in `crates/codebrix-hmd-session/src/drawing_services.rs` (`Reader`,
`Writer`, the services). This file, those two and the header (`crates/codebrix-hmd/include/codebrix_hmd.h`)
change together.

A drawing's DESCRIPTION is not one of these: it is a CBDS blob (`cbds-format.md`).

## Conventions

- Fields follow one another with NO padding, little-endian: `u8`, `bool` (one byte, 0 false), `u16`, `u32`,
  `i32`, `u64`, `f32`, `f64`.
- `str`: a `u32` byte length - `0xFFFFFFFF` for NONE (null) - then that many bytes of UTF-8.
- `rect`: four `f32`: x, y, width, height.
- `path`: `u32` verb count, the verbs (one `u8` each: 0 move, 1 line, 2 quadratic, 3 cubic, 4 close), `u32`
  float count, the floats (x, y pairs: one for move/line, two for quadratic, three for cubic, none for close).
- `missing`: `u32` count, then per character `u32` text index (a UTF-8 BYTE offset into the text as sent) and
  `u32` code point.
- `fonts`: `u32` count, then `u64` DRAWING-FONT handles (`cbhmd_drawing_font_create`, #105a), in the order of the
  managed `FontRegistry`'s registrations (the first is the default family).
- Every TEXT INDEX is a UTF-8 byte offset into the text sent (or, for a layout, into the answer's `text`); the
  managed side maps them to UTF-16 indices.
- Enumerations carry the managed enums' numbers: `TextAlign` 0 left, 1 centre, 2 right, 3 justify;
  `TextVerticalAlign` 0 top, 1 centre, 2 bottom; `TextTrimming` 0 none, 1 character ellipsis, 2 word ellipsis;
  `MissingCharacterMode` 0 font default, 1 tofu, 2 blank; `TextShapingMode` 0 whole paragraph, 1 per cluster;
  `PathFillRule` 0 non-zero, 1 even-odd; `PathBooleanOperation` 0 union, 1 intersection, 2 difference, 3
  exclusive or; `PathStrokeCap` 0 round, 1 butt, 2 square; `PathStrokeJoin` 0 round, 1 miter, 2 bevel;
  `StrokeWidthMode` 0 scales with the element, 1 fixed, 2 output pixels; `MaskMeaning` 0 coverage, 1 visible
  alpha, 2 hard-edged.
- Answers of unknown length come back through `(out, cap, out_len)`: a buffer too small is
  `CBHMD_ERR_BUFFER_TOO_SMALL` with the needed length in `out_len`, and the answer is kept for the calling
  thread, so the same request asked again with a large enough buffer is answered without being worked out again.

## Text (#110 `cbhmd_drawing_text`)

Request: `u32` magic "CBTX" (`0x58544243`), `u16` version 1, `u16` operation, `fonts`, then the operation's
fields. Answer: `u32` magic "CBTL" (`0x4C544243`), `u16` version 1, `u16` operation, then:

| op | request fields | answer fields |
|---|---|---|
| 0 layout | options: `f32` max_width (NaN none), `f32` max_height (NaN none), `u32` max_lines (0 none), `u32` align, `u32` vertical_align, `f32` line_spacing, `f32` line_height, `u32` trimming, `str` ellipsis, `bool` kerning, `u32` missing-character mode, `u32` shaping; `u32` run count; per run `str` text, `str` family (none: the default), `f32` size, `f32` tracking | `str` text (the runs joined), `f32` width, `f32` height, `u32` word count, `bool` truncated, `u32` shown text end; `u32` line count, per line `u32` text index, `u32` text length, `f32` top, height, baseline offset, left, width, ascent, descent, `u32` first cluster, `u32` cluster count, `bool` ends a paragraph; `u32` cluster count, per cluster `u32` text index, `u32` text length, `str` text, `u32` line, `i32` word (-1 none), `u32` run, `bool` white space, `bool` ellipsis, `f32` origin x, y, `f32` advance, `rect` bounds, `bool` has ink, `rect` ink bounds, `path` outline (layout coordinates); `missing` |
| 1 shape a line | `str` text, `f32` size, `str` family, `f32` tracking, `bool` kerning, `u32` missing-character mode, `u32` shaping | `f32` advance (tracking included), `str` the family resolved, `bool` right to left, `bool` has ink, `rect` ink bounds, `path` outline (x from 0, the baseline at y 0), `missing` |
| 2 missing characters | `str` text, `str` family | `missing` |
| 3 measure | `str` text, `f32` size, `f32` tracking, `str` family, `bool` kerning, `u32` shaping | `f32` advance width |

## Geometry (#111 `cbhmd_geometry`)

A `geometry`: `u32` fill rule, `u32` contour count; per contour `f32` start x, y, `bool` closed, `u32` segment
count; per segment `u8` kind (0 line, 1 quadratic, 2 cubic) and its points (end; control, end; control 1,
control 2, end). A contour has at least one segment.

Request: `u32` magic "CBGM" (`0x4D474243`), `u16` version 1, `u16` operation, `f64` tolerance (NaN: the
engine's default), `u32` geometry count, the geometries, then the operation's parameters. Answer: "CBGM",
version 1, the operation, ONE geometry.

| op | geometries | parameters |
|---|---|---|
| 3 combine | one or more (two: first with second; more: in order) | `u32` boolean operation |
| 4 stroke outline | one | `f32` width, `u32` cap, `u32` join, `f32` miter limit, `f32` dash offset, `u32` width mode, `u32` dash count, the dash lengths (`f32`) |
| 5 inflate | one | `f32` distance (negative shrinks), `u32` join, `f32` miter limit |
| 8 simplify | one | none |

Measuring, points and tangents, trims, bounds and containment are the managed side's own arithmetic (they are
not asked of the engine).

## SVG documents (#113a `cbhmd_svg_info`)

Request: `u32` magic "CBSV" (`0x56534243`), `u16` version 1, `u16` operation, `u64` the document's resource id
(an SVG uploaded with #105b; 0: the document follows), then for id 0: `str` markup, `u32` features (1 mix-blend
modes, 2 non-scaling strokes), `fonts`, `str` family; then for operation 1 an `f64` document time; then, for id 0 and
only when the document names separate SVG documents (`<image href="parts/badge.svg">`, read by the managed side when
it loaded the document from its file), a `u32` byte length and those documents in the layout of a CBDS SVG document
set after its markup (`cbds-format.md` section 7: the documents, then the links). A request that ends before it names
none. (An uploaded document, id not 0, was uploaded as the whole set.) Answer:
"CBSV", version 1, the operation, then:

- op 0 (the document's facts): `rect` bounds, `bool` declares a size, `bool` + `rect` drawn bounds, `bool` +
  `rect` natural source, `bool` has animations, `f64` animation duration (NaN none), `u32` SMIL animations,
  `u32` CSS animations; `u32` warning count, per warning `str` kind (the kind's name: the native and the managed
  warning enumerations correspond one to one by name), `str` message; `u32` node count, `u32` root index (0);
  the NODE TREE as the mirrored C# library compiles the document (the 2D crate's `SvgElementTree`: one node per
  compiled element, parents before children in document order): per node `i32` parent (-1 for the root), `u8`
  kind (the managed `DrawingSvgNodeKind` value: 0 unknown, 1 fragment, 2 group, 3 anchor, 4 use, 5 switch, 6
  image, 7 text, 8 marker, 9 path, 10 shape, 11 mask, 12 container), `str` id, `str` element name, `str` href,
  `str` target, `str` title (the three: an anchor's link; none for other kinds), `bool` visible, `bool`
  displayed (`display` is not `none`), `bool` renderable, `bool` + `rect` geometry bounds (the node's own
  coordinates), `bool` + `rect` document bounds, six `f32` own transform, six `f32` total transform (M11 M12 M21
  M22 M31 M32), then what a point hits: `bool` fill, `bool` stroke, `f32` stroke width, `bool` + a geometry in
  the geometry service's form (below) for a path's or shape's outline in its own coordinates; then what a hit
  test consults besides that (the 2D crate's `SvgElementNode` pointer_events / clips / mask, all in the node's own
  coordinates): `u8` pointer-events (0 visiblePainted, 1 visibleFill, 2 visibleStroke, 3 visible, 4 painted, 5
  fill, 6 stroke, 7 all, 8 none), the CLIPS (`u32` count; per clip `u32` shape count, per shape a geometry - the
  clip rule as its fill rule - and that shape's own clips in this same form; a point must be inside every clip,
  and a clip holds a point inside any of its shapes), `bool` mask + (when set) `bool` + `rect` the mask's
  rectangle (none: an empty mask that hides everything), `u32` shape count, per shape a geometry, `bool` fill,
  `bool` stroke, `f32` stroke width.
- op 1 (animations at a time): `f64` the time; `u32` part count; per part (sorted by id) `str` id, `bool` +
  six `f32` transform, `bool` + six `f32` motion, `f32` opacity (NaN: not animated), `u8` fill state (0 not
  animated, 1 none, 2 a colour) + `u32` colour (RGBA8, R in the low byte), `f32` fill opacity, `u8` stroke
  state + `u32` colour, `f32` stroke opacity, `f32` stroke width, `f32` dash offset (NaN: not animated), `u8`
  dash state (0 not animated, 1 none, 2 values: `u32` count and the `f32` values), `u8` visible (0 not animated,
  1 false, 2 true), `u8` visibility (same).

## SVG part bounds (#113b `cbhmd_svg_part_bounds`)

In: a CBDS blob (its resources uploaded), its drawing fonts, the managed side's element id of an SVG element, the
part's id (UTF-8). Out: four `f32` (x, y, width, height, drawing units) where the part is drawn at the
description's time through its overrides and the fit, and a found byte (0: the element is not an SVG document,
the id is unknown, or the part draws nothing). CPU work.

## Lottie documents (#115a `cbhmd_lottie_warnings`)

In: the JSON text, the most copies a repeater may make, whether solid layers are drawn. Out: `u32` count, then
per warning `str` kind (the kind's name: the native and the managed enumerations correspond one to one by name)
and `str` message.

## Picture edges (#120a `cbhmd_detail_from_edges`)

In: straight RGBA8 pixels, width, height, smoothing (a Gaussian sigma, pixels), full-detail percentile (0..1].
Out: width x height `f32` edge strengths 0..1, rows top first, into the caller's float buffer. A buffer of fewer
floats (`cap`) than the answer holds: `BUFFER_TOO_SMALL`, the count needed in the last error; nothing is
written past `cap`.

## Renders (#109 `cbhmd_drawing_render`)

In: a CBDS blob (its resources uploaded), its drawing fonts, `CbhmdDrawingRender` (size, what: 0 pixels, 1 a mask;
the mask's meaning; whether the background, the safe-area overlay and the debug overlay are drawn) and a layer
name (empty: all layers; a layer alone hides the others, which still serve as mattes). Out: width x height x 4
bytes: straight-alpha sRGB RGBA8 pixels, or `f32` mask values. WAITS for the GPU (the session's when one is given,
else the library's own).

## Ownership maps (#121 `cbhmd_drawing_ownership_map`)

In: a CBDS blob, its drawing fonts, a layer name (empty: all), width and height. Out: `u32` width, `u32` height,
`u32` element count; per element `u32` the managed side's element id, `str` its layer's name, six `f64` the matrix
that took its coordinates to the map's pixels (m11, m12, m21, m22, m31, m32); then width x height `i32` owners
(-1 none, else the element's index), rows top first. CPU work.
