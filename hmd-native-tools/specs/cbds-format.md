# CBDS - the CodeBrix drawing description format, version 1.2

A CBDS blob ("CodeBrix Drawing deScription", file extension `.cbds`) carries ONE 2D drawing - a C#
`CodeBrix.WebGpu.VR.Animation.DrawingSession` as it describes itself - from the managed side to the native library.
It is written by C# `CbdsWriter` (src/CodeBrix.WebGpu.VR.Core/Animation/Cbds/) and read by Rust `vr::cbds::read`
(crate codebrix-hmd-animation, src/vr/cbds/) into a `DrawingDescription` and the `DrawingResources` it names
(`read`, `read_with` with a resolver for resources that are not embedded, `read_with_fonts` when embedded documents
need the drawing's font files). The
native side keeps the description, evaluates every track, binding and time window at the drawing's clock every frame
and renders it into a panel's texture. Version 1 replaces the whole drawing on each commit; element ids are stable
across commits of one session so the native side can keep per-element caches.

This document, `CbdsFormat.cs` and `reader.rs` change together. The committed fixtures (tests/assets/cbds/*.cbds,
with a text dump of each beside it) are read by both test suites.

## 1. Conventions

- Little-endian everywhere. Records are packed with no padding; an `f64` or `i64` field may sit at any 4-byte
  position (readers copy the bytes).
- Units: drawing coordinates are the session's CALIBRATED units (SESN `calibration`), x to the right, y DOWN, origin at
  the top-left; the drawing is fitted into the texture it is rendered into with its aspect kept, centred. Angles are
  DEGREES, clockwise on screen. Times are SECONDS of the drawing's clock. Opacities are 0..1 unless a field says
  0..255.
- Colours (`col`): 4 bytes R, G, B, A - 8-bit sRGB-ENCODED colour with STRAIGHT alpha.
- Enumerations (`enum:Name`): a u32 holding the NUMERIC VALUE of the C# enum member (namespace
  CodeBrix.WebGpu.VR.Animation and below). The reader maps each to the native enum of the same member name; a member
  with no native counterpart is refused naming it.

### Field types

| Type | Bytes | Meaning |
|---|---|---|
| u32, i32, f32 | 4 | as named |
| u64, i64, f64 | 8 | as named |
| bool | 4 | u32 0 or 1 (any other value is refused) |
| idx | 4 | an index into the section named in the field's description; 0xFFFFFFFF = none |
| range | 8 | u32 first, u32 count: `count` items of the named section or pool from `first` |
| str | 8 | u32 byte offset into STRG, u32 byte length; offset 0xFFFFFFFF = null string. UTF-8, no terminator |
| col | 4 | a colour (above) |
| ocol | 8 | bool present, col colour (the colour is 0 when absent): an optional colour; absent = the inherited colour (the layer's, or the enclosing group's content colour) |
| pt | 8 | f32 x, f32 y |
| rect | 16 | f32 x, y, width, height |
| window | 16 | f64 start, f64 end, seconds; NaN = open on that side |
| xform | 28 | a transform: f32 translation x, y; anchor x, y; rotation (degrees); scale x; scale y. The anchor (element's own units) is what rotation and scale turn about |

## 2. Container

Header (32 bytes):

| Offset | Type | Field |
|---|---|---|
| 0 | 4 bytes | magic "CBDS" |
| 4 | u16 | major version (1) |
| 6 | u16 | minor version (2) |
| 8 | u32 | section count |
| 12 | u32 | reserved (0) |
| 16 | u32 | total length of the blob, bytes |
| 20 | 12 bytes | reserved (0) |

Then one 24-byte section table entry per section: u32 tag (4 ASCII bytes), u32 record size, u32 record count,
u32 reserved, u32 offset of the section from the blob's start, u32 length (= count x record size). Sections start at
multiples of 16 bytes and are zero padded; the blob's length is a multiple of 16.

VERSIONING: a reader refuses another MAJOR version. A higher MINOR version may append fields to records (the record
size in the table grows; a reader reads the fields it knows and skips the rest) and may add sections (a reader skips
tags it does not know). Every section of the reader's version must be present (empty ones too); a tag appears once.
A LOWER minor version than the reader's is refused: blobs are not stored, the managed library and the native library
ship together, and an older blob lacks sections the reader needs. Version 1.2 gave an SVG resource (RSRC kind 2) its
flag: bit 0, an SVG document set (section 7); its sections are 1.1's. Version 1.1 appended four fields to LAYR, gave SESN's
safe-area field its meaning and added the sections after FONT in the list below.

LIMITS (reader): at most 1024 sections; calibration sides 1..1048576; pictures 1..16384 pixels a side; groups (and
combined safe-area guides) nested at most 64 deep; every index, range and string checked against its section; no
element record used twice (no cycles); a safe-area guide never contains itself.

Writers write the sections in this order: STRG U32S F32S BLOB SESN LAYR ELEM KLIN KARR KCIR KELL KREC KPLY KPTH KTXT
KTBK TRUN TLOP KIMG KSPR SPSH KGRP KPAR PSYS PEMT PATH STRK FILL STOP EFCT MASK TRCK KEYF CURV BIND PTRV PTRN CAMR TRAN
TIML CUES DBGO RSRC FONT, then (1.1) KNOI KBST KBSS BSAN PICK RULE BMOR FROP SFIN WSRC WREF WRFL RIPL RDRP SWEL SAFE SGDE
SCRP SVGD KSVG SPRT LIMG LOTD KLOT KCAP CCUE CSTY FORM FMEM FSWY KOWN.

## 3. Pools

| Tag | Record | Content |
|---|---|---|
| STRG | 1 | UTF-8 bytes of every string |
| U32S | 4 | u32 values (path verbs, id lists, picture lists, font variation pairs) |
| F32S | 4 | f32 values (coordinates, dash patterns, curve samples, mask values) |
| BLOB | 1 | embedded resource contents (pictures' pixels) |

## 4. Records (size in bytes)

### SESN (64) - exactly one: the session

| Field | Type | Meaning |
|---|---|---|
| calibration | 2 x u32 | width, height of the calibrated drawing space |
| background | col | `BackgroundFillColor`: the colour under the layers |
| surface_clear | col | `SurfaceClearColor`: the colour a panel's texture is cleared to before the drawing (what shows outside the drawing rectangle; composited premultiplied over the world); never drawn by an export |
| layer_opacity | u32 | `LayerOpacity`, 0..255: every layer's alpha factor |
| active_stroke_opacity | u32 | `ActiveStrokeOpacity`, 0..255 |
| opacity | f32 | `Opacity`, 0..1: the whole drawing over its background |
| time | f64 | `Time`: the clock's time while no playback drives it |
| camera | idx CAMR | the camera, or none |
| transition | idx TRAN | the transition between two layers, or none |
| timeline | idx TIML | the timeline of the cues (the debug overlay's), or none |
| debug_overlay | idx DBGO | or none |
| background_image | idx RSRC | `BackgroundImage`: a picture stretched over the drawing rectangle (smooth sampling) over the background colour and under the layers, or none. Order: surface clear, background colour, background picture, layers |
| safe_area_overlay | idx SAFE | the safe-area overlay drawn over the frame (`SafeAreaOverlay`), or none |
| reserved | u32 | 0 |

### LAYR (108) - the layers, bottom first

| Field | Type | Meaning |
|---|---|---|
| name | str | unique within the drawing; bindings and transitions name layers by it |
| color | col | the colour of elements without one |
| opacity | f32 | 0..1 (the resting value when an Add/Multiply binding drives it) |
| visible | bool | `IsVisible` |
| parallax | f32 | 0 = fixed to the frame (a heads-up layer), 1 = moves fully with the camera |
| window | window | `StartTime`, `EndTime` |
| transform | xform | the layer's transform (resting values) |
| blend | enum:SessionBlendMode | over the layers under it |
| effects | idx EFCT | blur/shadow/glow of the whole layer, or none |
| mask | idx MASK | or none |
| safe_area_checked | bool | |
| elements | range ELEM | the layer's elements in drawing order |
| frame_operations | idx FROP | (1.1) vignette / tone curve / gamma / bloom over the layer's picture, or none |
| surface_finish | idx SFIN | (1.1) the lit canvas weave and paint thickness of a painted layer, or none |
| refraction | idx WREF | (1.1) the layer seen through water, or none |
| reflection | idx WRFL | (1.1) the layer mirrored below a waterline, or none |

### ELEM (88) - every element (a layer's or a group's elements take contiguous ranges)

| Field | Type | Meaning |
|---|---|---|
| id | u32 | the element's id, unique within the drawing, stable across the session's commits (a new session numbers 1, 2, 3 ... in writing order) |
| kind | u32 | 1 line KLIN, 2 arrow KARR, 3 circle KCIR, 4 ellipse KELL, 5 rectangle KREC, 6 polyline KPLY, 7 path KPTH, 8 text KTXT, 9 text block KTBK, 10 image KIMG, 11 sprite KSPR, 12 group KGRP, 13 particles KPAR; (1.1) 14 noise KNOI, 15 brushstroke KBST, 16 brushstroke set KBSS, 17 SVG document KSVG, 18 Lottie animation KLOT, 19 captions KCAP (on a layer only, not in a group), 20 ownership map KOWN |
| payload | idx (the kind's table) | the kind-specific record |
| parent | idx ELEM | the enclosing group's record, or none (informative) |
| transform | xform | resting values |
| opacity | f32 | 0..1, resting value |
| blend | enum:SessionBlendMode | |
| window | window | `StartTime`, `EndTime` |
| effects | idx EFCT | or none |
| mask | idx MASK | a GROUP's mask (other kinds: none) |
| safe_area_checked | bool | |
| children | range ELEM | a group's children (other kinds: empty) |

Freehand strokes (C# `Stroke`) cross as kind 7: the polyline of their points with a round-capped, round-joined
stroke of their width in the inherited colour (a one-point stroke: a filled dot).

### Kind tables

| Tag (size) | Fields |
|---|---|
| KLIN (28) | pt start, pt end, f32 stroke_thickness, ocol color |
| KARR (32) | pt start, pt end (the head), f32 stroke_thickness, ocol color, f32 head_length (NaN = the default) |
| KCIR (32) | pt center, f32 radius, f32 stroke_thickness, ocol color, bool filled, idx FILL fill (replaces the colour) |
| KELL (36) | pt center, f32 radius_x, f32 radius_y, f32 stroke_thickness, ocol color, bool filled, idx FILL fill |
| KREC (40) | rect, f32 corner_radius, f32 stroke_thickness, ocol color, bool filled, idx FILL fill |
| KPLY (32) | range points (into F32S: `count` POINTS, 2 values each), f32 stroke_thickness, ocol color, bool closed, bool filled, idx FILL fill |
| KPTH (56) | idx PATH geometry (a morph's first path), idx STRK stroke (none = not outlined), ocol stroke_color, ocol fill_color (present = filled in that colour), idx FILL fill, f32 trim_start, f32 trim_end, f32 trim_offset (fractions of the length; 0, 1, 0 = whole); (1.1) bool has_morph, idx PATH morph_to, u32 samples (per contour; 0 = from the lengths; else 2..65536), f32 morph_fraction (`PathShape(PathMorph, ...)`; the resting value under a `MorphFraction` binding) |
| KTXT (60) | str text, pt origin (start of the first baseline), f32 size (em, drawing units), ocol color, idx FILL fill, enum:TextAlign align, f32 tracking (fraction of the size), str family (the resolved family name), bool kerning, enum:MissingCharacterMode missing_characters, enum:TextShapingMode shaping (both members; PerCluster is drawn by the earlier font stack's rules: section 6) |
| KTBK (72; 64 in the first 1.1 writers) | range TRUN runs, idx TLOP layout, pt origin (top-left of the block), ocol color (a plain block's colour; an outlined block's OUTLINE colour), idx FILL fill (gradient), idx STRK stroke (the outline), ocol fill_color (an outlined block's fill colour), i32 first_cluster, i32 cluster_count (-1 = to the end: a PIECE of a block, as `CreatePieces` / text along a path make them, resolved against the layout as C# resolves it), enum:TextUnit reveal_unit, f32 reveal_count (+infinity = all shown), f32 reveal_softness, then (a 72-byte record) enum:TextStrokePlacement stroke_placement (0 centre, 1 outside), u32 merge_overlaps (0/1: the outline drawn round the glyphs' merged shapes); a 64-byte record (the first 1.1 writers) has neither: centred, not merged |
| TRUN (36) | str text, str family (null = the first registered), f32 size, ocol color, f32 tracking, (1.1) idx FILL fill (the run's own gradient) |
| TLOP (52) | f32 max_width (NaN none), f32 max_height (NaN none), u32 max_lines (0 = any), enum:TextAlign align, enum:TextVerticalAlign vertical_align, f32 line_spacing, f32 line_height, enum:TextTrimming trimming, str ellipsis, bool kerning, enum:MissingCharacterMode missing_characters, enum:TextShapingMode shaping |
| KIMG (52) | idx RSRC picture, rect destination, bool has_source, 4 x i32 source rectangle (pixels), enum:ImageSampling sampling, ocol tint |
| KSPR (36) | idx SPSH sheet, rect destination, f64 frames_per_second, enum:SpritePlayback playback, enum:ImageSampling sampling |
| SPSH (12) | range frames (into U32S: RSRC indices, one picture per frame), u32 reserved |
| KGRP (8) | ocol content_color (its children's inherited colour) |
| KPAR (12) | idx PSYS system, f32 softness, enum:ParticleEdgeMode edge. The system is evaluated at the DRAWING'S CLOCK every frame (also inside groups). The native dot is the falloff formula in both modes (the GPU shades each dot per output pixel); `Falloff` composites the dots first, so an element opacity or blend applies to them as a whole (natively a group) |
| PSYS (16) | i64 seed, range PEMT emitters |
| PEMT (112) | f32 x, y, spawn_radius, rate; u32 burst; f64 start_time, end_time, lifetime, lifetime_variation; f32 direction, spread, speed, speed_variation, gravity_x, gravity_y, drift_x, drift_y, start_size, end_size, size_variation, start_opacity, end_opacity; col start_color, end_color |
| KNOI (88) | (1.1) rect area, enum:DrawingNoiseKind kind, i64 seed, f32 frequency (lattice cells per unit), f64 z (NaN = 2D noise), u32 octaves (1..30), f64 lacunarity, f64 gain, f64 offset_x, f64 offset_y, range STOP ramp (the `ColorRamp`'s stops; written always), enum:ColorInterpolation interpolation (the ramp's) |
| KBST (44) | (1.1) pt center, f32 length, f32 width, f32 angle, f32 bend, f32 profile, ocol color (absent: inherited; absent with a fill), idx FILL fill (C#'s fill constructor), f32 progress (0..1; the resting value under a `Progress` binding) |
| KBSS (84) | (1.1) idx RSRC set (kind 4; a transition's FIRST set), idx RSRC tips (kind 5) or none, f64 time_offset, f32 head_softness, bool tip_mirroring, bool has_boil, f32 boil rate, offset, turn, size, u32 boil seed, bool has_flow, u32 flow seed, f32 flow frequency, speed, turn, range BSAN anchors (at most 256), idx PICK pickup (none = each record's own colour), idx BMOR transition (none = a plain set) |
| BSAN (36) | (1.1) u32 kind (0 fixed, 1 follow an element), u32 element id (kind 1: the element whose CURRENT transform the strokes follow), xform transform (kind 0) |
| PICK (32) | (1.1) idx RSRC picture (kind 1: the `StrokeColorSource`'s pixels), rect place, u32 taps (1, 3 or 5), f32 own_weight (0..1), idx RULE rules or none |
| RULE (40) | (1.1) bool has_palette, range U32S pigments (each a col as the u32 R \| G<<8 \| B<<16 \| A<<24), f32 snap, enum:PaletteMode mode, bool has_broken, f32 hue, f32 chroma, f32 lightness, u32 seed (broken colour) |
| BMOR (40) | (1.1) idx RSRC from (kind 4), idx RSRC to (kind 4), range U32S pairs (the range counts PAIRS: two u32 each, the stroke of the first set and of the second, 0xFFFFFFFF = none; as C# `BrushStrokeMorph.Pairs`), i64 seed, f32 spread (0..1, below 1), range F32S delays (each slot's rank 0..1 under the spread, as C# ranked them by its arrival order; empty when the spread is 0), f32 fraction (`MorphFraction`; the resting value under a binding) |

### Shared records

| Tag (size) | Fields |
|---|---|
| PATH (20) | enum:PathFillRule fill_rule, range verbs (U32S), range coordinates (F32S, x/y values). Verbs: 0 move (1 point), 1 line (1), 2 quadratic (control, end), 3 cubic (control 1, control 2, end), 4 close (none). A segment needs a preceding move; all coordinates are used |
| STRK (36) | f32 width, enum:PathStrokeCap cap, enum:PathStrokeJoin join, f32 miter_limit, range dashes (F32S; empty = solid), f32 dash_offset, enum:StrokeWidthMode width_mode, u32 reserved |
| FILL (36) | u32 kind (1 linear, 2 radial), pt a (start / centre), pt b (end / (radius, 0)), enum:GradientSpread spread, enum:ColorInterpolation interpolation, range STOP stops |
| STOP (8) | f32 position (0..1), col color |
| EFCT (36) | f32 blur_radius, col shadow_color, pt shadow_offset, enum:ShadowDirection shadow_direction, f32 shadow_blur_radius, col glow_color, f32 glow_radius, f32 glow_strength |
| KOWN (60) | (1.1) an ownership map's picture (`OwnershipShape`): u32 width, u32 height, range U32S owners (one i32 per pixel, rows top first: -1 nobody, else an element index), u32 element_count, range U32S colours (a col per element as the u32 R \| G<<8 \| B<<16 \| A<<24), rect destination, col unowned, ocol seam_color, f32 seam_strength. Coloured on the GPU (seams included) |
| SVGD (24) | (1.1) an SVG document: idx RSRC markup (kind 2; its handle is the C# document's id << 32 \| its load version, so a reloaded document crosses again), u32 features (C# `DrawingSvgFeatures`: 1 mix-blend-mode and isolation, 2 non-scaling strokes; a feature off ignores the property, as C#), range U32S fonts (FONT indexes: the document's own registered fonts, written after the session's), str default_family (none: the first of them). An embedded document is parsed once per blob with the font files the caller's font set has under those names; (1.2) a markup resource that is an SVG document set is parsed with its separate documents (section 7) |
| KSVG (108) | (1.1) idx SVGD document, rect destination, enum:DrawingSvgAspect aspect, bool has_source, rect source (document units), bool clip_to_document, bool play (own animations), bool has_clock, f64 clock (the shape's own `Time` when the application set it; otherwise the drawing's clock, also when `BindDocumentAnimations` bound it), f64 time_offset, f64 time_scale, bool loop, f64 hold (NaN none), range SPRT parts, range LIMG images (the document's `<image>` pictures by href as written: `data:` URLs decoded by C#, (1.2) those of its separate documents included, and the raster files the documents name by href - `<image>` and `<feImage>` - read and decoded by C# when the document was loaded from its file) |
| SPRT (56) | (1.1) a part's resting override: str id, pt translation, f32 rotation, f32 scale_x, f32 scale_y, bool has_pivot, pt pivot, f32 opacity, bool visible, f32 trim_start, f32 trim_end. A part the document lacks is refused |
| LIMG (12) | (1.1) str key (an SVG `href` as written - (1.2) one written inside separate document n of an SVG document set (section 7): U+0001, n in decimal, U+0001, then the href, since an href is relative to the document that writes it - or a Lottie image asset's id), idx RSRC picture |
| LOTD (12) | (1.1) a Lottie document: idx RSRC json (kind 3), u32 max_repeater_copies, bool draw_solid_layers |
| KLOT (92) | (1.1) idx LOTD document, rect destination, enum:DrawingLottieAspect aspect, enum:LottiePlayback playback, f64 speed, u32 range kind (0 whole, 1 frames, 2 a marker), f64 range start, f64 range end (frames), str marker, f64 begin_time, f64 start_offset, bool whole_frames, range LIMG images (each image asset's picture: the shape's `SetImage` one, else the document's embedded `data:` one) |
| KCAP (40) | (1.1) range CCUE cues, idx CSTY style (none: the default), bool has_layout, u32 layout width, u32 layout height, rect safe_area (the layout's, calibrated units). C#'s `CaptionPlacement.SafeArea` (the default) places captions in that safe area (the whole frame without a layout), `Frame` against the frame kept the style's margin from its edges |
| CCUE (84) | (1.1) f64 start, f64 end, str text, str identifier, bool has_position, position (28: f32 anchor x, y; enum:LayoutReference reference; pt offset; pt fraction offset), bool has_align, enum:TextAlign align, idx CSTY style (a cue's own) or none, str settings |
| CSTY (116) | (1.1) str family, f32 size, col text_color, idx FILL text_fill, ocol outline_color, f32 outline_width, ocol background_color, f32 padding_x, padding_y, corner_radius, max_width_fraction, enum:TextAlign align, f32 line_spacing, u32 max_lines, position (28), f32 cue_spacing, u32 placement (C# `CaptionPlacement`: 0 safe area, 1 frame), f32 margin, enum:TextShapingMode shaping, enum:MissingCharacterMode missing_characters |
| FORM (8) | (1.1) a formation (C# `BindFormation`): range FMEM members (the members that travel). Its resting and travelling elements are ordinary elements of their layers with the time windows C# gave them; the formation only poses the travelling ones |
| FMEM (104) | (1.1) u32 kind (1 `StraightArrival`, 2 `CurvedArrival`, 3 `SpiralArrival`, 4 `SwayingFallArrival`, 5 an application's `IArrivalPath`, sampled), f64 start_time, f64 arrival_time, pose start (20: f32 x, y, rotation, scale_x, scale_y; kinds 1, 2), pose target (20), enum:EasingKind easing (kinds 1-3), f32 bend (kind 2) or start_radius (kind 3), f32 start_angle, f32 turns, f32 start_scale, bool spins_with_path (kind 3), idx FSWY (kind 4), range F32S poses (kind 5; the range counts POSES of 5 values, at evenly spaced times from the start to the arrival: 60 a second of travel, at least 64, at most 1024; interpolated linearly), range U32S travelling (element ids: each takes the pose as its whole transform while the member travels) |
| FSWY (104) | (1.1) a swaying fall's parameters as its random draw gave them: 12 x f64 sink_speed, sway, swing_period, bob, rock, spin, flip_rate, flip_phase, drift, flutter, flutter_rate, phase; range F32S air offset (the application's `Func<double, double>` sampled from the start to the arrival like kind 5's poses; empty = none) |
| FROP (60) | (1.1) bool has_tone_curve, f32 k, f32 gain, bool has_gamma, f32 exponent, bool has_vignette, f32 center_x, center_y, radius_x, radius_y, strength, minimum (calibrated units), bool has_bloom, f32 sigma, f32 gain |
| SFIN (44) | (1.1) f32 light_angle, light_elevation, relief, impasto, gloss, bool has_weave, f32 spacing, depth, irregularity, angle, u32 seed |
| WSRC (32) | (1.1) a water source: u32 kind (1 ripples, 2 a height picture), idx RIPL field (kind 1), idx RSRC picture (kind 2: its RED channel is the height, 128 = still), rect place (kind 2), f32 height (kind 2) |
| WREF (72) | (1.1) idx WSRC source, f32 strength, shading, light_angle, light_elevation, bool has_glints, f32 amount, sharpness, col color, bool has_caustics, f32 strength, frequency, speed, focus, i64 seed, col color, bool follows_layer |
| WRFL (36) | (1.1) f32 line, gap, opacity, fade_distance, col tint, f32 streak, idx WSRC water or none, f32 water_strength, bool follows_layer |
| RIPL (128) | (1.1) rect place, f32 speed, wavelength, rings, decay, height, bool walls, range RDRP drops, bool has_rain, f32 rate, f64 start, f64 end (NaN none), f32 min_strength, max_strength, min_size, max_size, bool has_area, rect area, i64 seed, bool has_swell, range SWEL waves |
| RDRP (24) | (1.1) pt center, f64 time, f32 strength, f32 size |
| SWEL (20) | (1.1) f32 angle, wavelength, height, speed, phase |
| SAFE (36) | (1.1) idx SGDE guide, col mask_color, f32 opacity, col outline_color, f32 outline_width, f64 time (NaN = the drawing's), f64 duration (NaN none) |
| SGDE (68) | (1.1) str name, str source, f32 top, bottom, left, right (margins, fractions), range SCRP crops, u32 time_rule (0 none, 1 between, 2 final seconds), f64 start (between) or seconds (final), f64 end (between), range U32S parts (SGDE indexes of a combined guide's parts, written before it; non-empty = `SafeAreaGuide.Combine`, its own margins and crops unused) |
| SCRP (16) | (1.1) str name, f32 aspect_width, f32 aspect_height |
| MASK (56) | enum:DrawingMaskKind kind (0 inside a path, 1 outside a path, 2 a layer matte, 3 a plane of values), idx PATH path, str layer (kind 2), bool inverted, bool antialiased, rect destination (kind 3), u32 width, u32 height, range values (F32S, kind 3: width x height values 0..1, rows top first) |

### Animation records

| Tag (size) | Fields |
|---|---|
| TRCK (16) | u32 kind (0 bool, 1 float, 2 point, 3 colour), enum:TrackLoopMode loop_mode, range KEYF keys (in time order) |
| KEYF (60) | f64 time, 4 x f32 value (bool: v0 >= 0.5; float: v0; point: v0, v1; colour: R, G, B, A as 0..255), easing (below) |
| easing (36) | u32 type (0 named, 1 hold, 2 cubic Bezier, 3 steps, 4 sampled curve), enum:EasingKind kind (type 0), 4 x f32 Bezier x1, y1, x2, y2 (type 2), i32 steps (type 3), enum:StepPosition position (type 3), idx CURV curve (type 4). A key's easing shapes the segment ARRIVING at it |
| CURV (8) | range samples (F32S): an easing function given in C# as a `Func<double, double>`, SAMPLED at 256 evenly spaced t over 0..1 (first at 0, last at 1), linearly interpolated natively |
| BIND (56) | u32 kind (0 track on a property, 1 along a path, 3 train along a path, (1.1) 4 a track on an SVG part: target an element (the SVG element), `part` its id), u32 target_kind (0 element, 1 layer, 2 camera), u32 target_id (element id), str layer (target_kind 1), enum:AnimatedProperty property, idx TRCK track (kind 1, 3: the progress track), enum:BindingMode mode, idx PATH path (kinds 1, 3), idx options (kind 1: PTRV; kind 3: PTRN), range elements (U32S element ids, kind 3), str part (kind 4: the SVG part's element id; otherwise null) |
| PTRV (20) | bool orient_to_path, f32 rotation_offset, bool extend_beyond_ends, f32 roll_radius, f32 upright_at_progress |
| PTRN (60) | f32 spacing, idx TRCK spacing_scale, f64 stagger, enum:StaggerOrder order, bool orient_to_path, f32 rotation_offset, bool extend_beyond_ends, f32 roll_radius, bool roll_on_baseline, f32 upright_at_progress, idx TRCK scale_along_path, idx TRCK opacity_along_path, bool anchor_at_center, bool settle_in_place |
| CAMR (28) | pt pan, f32 zoom, f32 rotation, bool has_pivot, pt pivot |
| TRAN (56) | str outgoing layer, str incoming layer, enum:DrawingTransitionKind kind, enum:DrawingTransitionDirection direction, f32 softness, col color, f32 fraction (when no track), idx TRCK fraction track; (1.1) f32 angle_degrees (`AngledWipe`), pt center (`Iris`, calibrated units), enum:DrawingWipeProfile profile (wipes, angled wipes, irises) |
| TIML (24) | f64 duration, f64 frames_per_second, range CUES cues |
| CUES (60) | str name, f64 start, f64 end (a marker: start = end), easing (36) |
| DBGO (36) | str family (null = the first registered), enum:DebugOverlayCorner corner, bool show_timecode, bool show_frame_number, bool show_cues, f32 text_size, col text_color, col plate_color |

Staggers (`BindStagger`) cross as the per-element track bindings C# makes of them. Element and layer values driven by
Add or Multiply bindings are written as their RESTING values (C# keeps the value at the first combining bind), so the
native side combines from the same base.

### Resources and fonts

| Tag (size) | Fields |
|---|---|
| RSRC (32) | u32 kind, u32 flags, u64 handle (the managed side's handle; 0 for an embedded one), u32 width, u32 height, range data (BLOB bytes; empty = not embedded: the native side has it by handle). KINDS: 1 picture (straight RGBA8, sRGB-encoded, rows top first; flags 0); 2 an SVG document's markup and 3 a Lottie document's JSON (UTF-8; width and height 0; an SVG document's flags: 0 its markup, (1.2) bit 0 an SVG document SET, section 7); 4 brushstroke records (width = the record count, height 1; flags bit 0 = own weights follow): 64 bytes each - f32 center x, y, length, width, angle, bend, profile; col color; f32 load; u16 tip, u16 first anchor, u16 second anchor, u16 reserved; f32 anchor_blend, start, end; u32 seed; u32 reserved - then one own-weight byte per record (255 = 1); 5 brush tips (width x height = a tip at level 0, powers of two; flags = the number of tips, 1..255): every mip level from width x height down to 1 x 1, each `tips x height x width` texels of two bytes (coverage, height), as C# `BrushTips` made them; 6 a LIVE picture (C# `LivePicture`, a VR addition: width x height; its pixels change IN PLACE by writes that cross separately by its handle, the description staying as it is; embedded, a snapshot of its pixels). A stroke colour source (`StrokeColorSource`) and a water height picture cross as kind 1 |
| FONT (28) | str name (what text asks for), str declared_family, idx RSRC (reserved, none: font files cross separately as process-wide native fonts), range variations (U32S pairs: tag as 4 ASCII bytes, value as f32 bits; the range counts PAIRS) |

## 5. What a description cannot carry

The 1.1 writer refuses these with a message naming them (never written approximately):

- An `AnimatedShape` made by a FACTORY (`Func<double, DrawingShape>`): application code that runs every frame cannot
  cross in a description replaced whole on commit. Describe the changing parts with keyframe tracks and bindings.
  (Captions, the one built-in animated shape, cross as KCAP.)
- A binding that drives a callback (`Action<double>` / `Func<double, T>`), and custom `DrawingShape` subclasses.
- `TextShapingMode.PerCluster` (KTXT, TLOP, CSTY) with text in a `FontRegistry` made with
  `UseLegacyEmptyGlyphLayout`: that registry's empty glyphs took boxes that depended on the order glyphs had been
  looked up in the process, which no description can carry. (Per-cluster shaping itself crosses: section 6.)

Not in a description, by design:

- A `KeyframePlayer`: its paint function is application code called per keyframe; the application renders its
  frames and writes them into a `LivePicture` (RSRC kind 6) that an image shape shows.
- The wipe between TWO drawings (`SessionWipe`): a property of the panel that shows two drawings, not of either
  drawing; the native side draws it with `Drawing::render_wipe(second, wipe, ...)` from the wipe's five values
  (progress, edge kind, angle or centre, softness), which the application sets as its frame's time goes.

## 6. Per-cluster shaping

`TextShapingMode.PerCluster` (KTXT.shaping, TLOP.shaping, CSTY.shaping = 1) asks the reader's text engine for the text
layout of CodeBrix.Imaging.Drawing's earlier versions, which ran on CodeBrix.Imaging's font stack. The native engine
applies that stack's rules (codebrix-hmd-animation, `text/per_cluster.rs`):

- The run (a paragraph's part in one run; a single line) is ordered by the Unicode bidirectional algorithm without
  explicit embeddings, each level run shaped in its direction; nothing is composed or reordered (a combining mark
  typed after its base stays a character of its own); positioning does not reach across a soft hyphen, a zero width
  space, a word joiner or a direction mark.
- Each glyph reports a width: its character's advance (a tab's four times, a lone joiner's 0, a character shaped into
  several glyphs their sum), scaled by `size / (units per em x 72)` and then by 72; when that advance is 0 (a combining
  mark), the glyph's left side bearing plus its ink width instead. An invisible character keeps the glyph the font maps
  it to and advances by it, but draws nothing.
- Clusters follow the glyphs' characters in drawing order (a glyph whose character is the next unassigned one starts a
  cluster; one whose character comes later starts one there; any other adds its width to the cluster before;
  default-ignorable characters add 0). Lines break, align, justify and trim as for whole-paragraph shaping.
- Each cluster's characters are laid out again alone and drawn from the cluster's pen, on a baseline below the
  cluster's line box top (paragraph baseline minus the font's ascent) by the largest ascent of its characters, a glyph
  above the font's ascender (negative top side bearing) raising its character's ascent by its excess.
- A single line neither tracked nor drawing missing characters in a mode of its own is laid out as one such line and
  is as wide as the sum of its glyphs' widths.

The values agree with the source library to about 1e-5 drawing units for Roboto and Open Sans (the crate's
`per_cluster_tests` compare every position, advance, width and ink box with the library's own numbers). Fonts whose
horizontal metrics table is shorter than their glyph list (Doto) differ: the source library gives every glyph past the
table's second entry the table's FIRST advance, where the font format (and this engine) gives the last.

## 7. SVG document sets (1.2)

An SVG document whose `<image>` elements name SEPARATE SVG documents (`<image href="parts/badge.svg">`) crosses as ONE
resource, RSRC kind 2 with flags bit 0: the document's markup and the texts of the documents it names, so that wherever
the native side parses it - an embedded description, an uploaded resource (#105b passes the same flags and bytes), the
synchronous SVG service - it has every document it needs at once. The native side reads no files; the managed side reads
them when the document is loaded from its file (C# `DrawingSvg.Load(path)`, by the rules of the mirrored library: an
href relative to the referring document's file and its `xml:base`, a path ending in `.svg` or `.svgz`, only `file:`
URIs, each file read once). A document that names none crosses as its markup alone (flags 0), as in 1.1.

The contents, little-endian, with no padding:

| Field | Meaning |
|---|---|
| u32 length, UTF-8 bytes | the document's own markup (document 0) |
| u32 document count | the separate documents, at most 256; numbered 1, 2, 3 ... in this order |
| per document: u32 length, UTF-8 bytes | its text |
| u32 link count | at most 4096 |
| per link: u32 from, u32 length + UTF-8 href, u32 to | `href`, as written in an `<image>` of document `from` (0 = the document itself), names document `to` (0 = the document itself: a reference back to it). The href is not empty; a document names a document by an href once |

Nothing may follow the last link; every count, length and document number is checked, and a set that breaks a rule is
refused naming what is wrong.

DRAWN (crate codebrix-hmd-animation, `svg::SvgExternalDocuments`): an href a document's links name is drawn exactly as the
same document embedded as a `data:` URL - parsed with a nested document's options (the same fonts), placed by the
element's `preserveAspectRatio`, clipped to the element's box - and the nested document's own hrefs are looked up in
ITS links (an `<image>` inside it clipped to its own element's box). The element tree gives the image the mirrored
library's box: the document's own size placed by `preserveAspectRatio`, or the element's whole box for a separate
document whose root states no size (width and height 100% or absent). A document that names a document it is itself drawn inside (a
cycle) is not drawn there (the mirrored library's rule); separate documents nest at most 16 deep, and at most 256 of
them are parsed for one load (a document placed twice from the same place is parsed once); each of these, and a
document whose text cannot be parsed, is reported as `NestedSvgImageNotDrawn` naming the href. An href nothing was
supplied for is reported as `ImageNeedsPixels`, naming the href.
