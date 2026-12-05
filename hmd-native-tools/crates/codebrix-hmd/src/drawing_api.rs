//! The C functions added in ABI 1.3: 2D DRAWINGS (`codebrix_hmd_session::drawings` and
//! `codebrix_hmd_session::drawing_services`), numbered as in the header's function list: panels showing drawings (#103), drawings (#105-#108), renders (#109), text
//! (#110), geometry (#111), ownership maps (#121), and the additions #105a (drawing fonts), #105b
//! and #105c (resources), #105d-f (live pictures), #113a (an SVG document's facts and animations), #113b (an SVG part's bounds),
//! #115a (a Lottie document's warnings) and #120a (a picture's edge detail).
//! The rules of the crate documentation apply to every one; the structs are in
//! [`crate::types_drawing`]; the binary request and answer layouts of #109-#111, #113a, #115a and
//! #121 are in `hmd-native-tools/specs/drawing-services-format.md`.
//!
//! ANSWERS OF UNKNOWN LENGTH (#110, #111, #113a, #115a, #121) are copied into the caller's buffer
//! (`out`, `cap`, `out_len`); a buffer too small is `BUFFER_TOO_SMALL` with the needed length in
//! `out_len`, and the answer is KEPT for the calling thread: the same request asked again with a
//! large enough buffer is answered from it without being worked out again.

use std::cell::RefCell;

use codebrix_hmd_session::codebrix_hmd_animation::{LinePaint, PointF, SessionPaint, SessionRenderOptions, SessionWipe, WipeEdge};
use codebrix_hmd_session::codebrix_hmd_animation::paths::{PathStrokeStyle, PathStrokeStyleOptions};
use codebrix_hmd_session::codebrix_hmd_animation::text::FontVariation as AnimFontVariation;
use codebrix_hmd_session::codebrix_hmd_animation::vr::cbds::CbdsDrawing;
use codebrix_hmd_session::drawing_services as services;
use codebrix_hmd_session::drawings::{AttachSpec, ClockChange, StereoSpec, default_look};
use codebrix_hmd_session::{Handle, HandleKind, Session};

use crate::types_scene::FontVariation;
use crate::types_drawing::*;
use crate::{CbhmdSession, Fail, Outcome, bytes_in, guard, read_in, session, status, text_in, write_out};

thread_local! {
    /// The calling thread's last answer that did not fit its buffer: (a hash of the request, the answer).
    static KEPT: RefCell<Option<(u64, Vec<u8>)>> = const { RefCell::new(None) };
}

fn request_hash(parts: &[&[u8]]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for p in parts {
        p.hash(&mut h);
    }
    h.finish()
}

/// Copies an answer into the caller's buffer (kept for a retry when it does not fit); `make` works
/// it out unless the same request's answer is kept.
///
/// # Safety
///
/// `out` has `cap` writable bytes (or is null with `cap` 0); `out_len` is writable or null.
unsafe fn answer(key: u64, make: impl FnOnce() -> Result<Vec<u8>, String>, out: *mut u8, cap: u32, out_len: *mut u32) -> Outcome {
    let kept = KEPT.with(|k| k.borrow_mut().take().filter(|(h, _)| *h == key).map(|(_, a)| a));
    let bytes = match kept {
        Some(a) => a,
        None => make().map_err(Fail::arg)?,
    };
    let n = u32::try_from(bytes.len()).map_err(|_| Fail::arg("the answer is larger than 4 GiB"))?;
    if !out_len.is_null() {
        // SAFETY: the caller's contract.
        unsafe { out_len.write(n) };
    }
    if n > cap || (n > 0 && out.is_null()) {
        KEPT.with(|k| *k.borrow_mut() = Some((key, bytes)));
        return Err(Fail::new(status::BUFFER_TOO_SMALL, format!("the buffer holds {cap} bytes; the answer needs {n}")));
    }
    // SAFETY: `n <= cap` bytes are writable at `out`.
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), out, n as usize) };
    Ok(status::OK)
}

fn out_handle(out: *mut u64, h: Handle) -> Result<(), Fail> {
    if out.is_null() {
        return Err(Fail::arg("out is null"));
    }
    // SAFETY: checked above; the caller's contract.
    unsafe { out.write(h.0) };
    Ok(())
}

/// The drawing-font handles given with a call.
///
/// # Safety
///
/// `fonts` points to `count` readable handles (or is null with 0).
unsafe fn font_handles(fonts: *const u64, count: u32) -> Result<Vec<Handle>, Fail> {
    if count == 0 {
        return Ok(Vec::new());
    }
    if fonts.is_null() {
        return Err(Fail::arg(format!("fonts is null but its count is {count}")));
    }
    // SAFETY: the caller's contract.
    Ok(unsafe { std::slice::from_raw_parts(fonts, count as usize) }.iter().map(|h| Handle(*h)).collect())
}

fn font_set(handles: &[Handle]) -> Result<codebrix_hmd_session::codebrix_hmd_animation::vr::FontSet, Fail> {
    services::font_set(handles).map_err(|m| Fail::new(status::INVALID_HANDLE, m))
}

fn color(packed: u32) -> codebrix_hmd_session::codebrix_hmd_animation::Color {
    let b = packed.to_le_bytes();
    codebrix_hmd_session::codebrix_hmd_animation::Color::from_rgba(b[0], b[1], b[2], b[3])
}

/// A look as the session draws it (`dashes`: the attach call's dash array).
fn look_in(l: &DrawingLook, pool: &str, dashes: &[f32], refractions: Option<&CbdsDrawing>) -> Result<SessionRenderOptions, Fail> {
    let blend = services::blend_mode(l.blend).map_err(Fail::arg)?;
    if !(0.0..=1.0).contains(&l.opacity) {
        return Err(Fail::arg(format!("a look's opacity is {}; it must be within 0..1", l.opacity)));
    }
    let paint = match l.paint {
        0 => SessionPaint::AsAuthored,
        1 => {
            let first = l.line_dash_first as usize;
            let pattern = first.checked_add(l.line_dash_count as usize).and_then(|end| dashes.get(first..end)).ok_or_else(|| Fail::arg("a line paint's dash pattern lies outside the dash array"))?;
            let stroke = PathStrokeStyle::new(
                l.line_width,
                PathStrokeStyleOptions {
                    cap: services::cap(l.line_cap).map_err(Fail::arg)?,
                    join: services::join(l.line_join).map_err(Fail::arg)?,
                    miter_limit: l.line_miter_limit,
                    dash_pattern: (!pattern.is_empty()).then(|| pattern.to_vec()),
                    dash_offset: l.line_dash_offset,
                    width_mode: services::width_mode(l.line_width_mode).map_err(Fail::arg)?,
                },
            )
            .map_err(Fail::arg)?;
            let mut line = LinePaint::new(stroke, color(l.line_color));
            if l.has_line_fill != 0 {
                line = line.with_fill(color(l.line_fill));
            }
            SessionPaint::Line(line)
        }
        2 => SessionPaint::Flat,
        p => return Err(Fail::arg(format!("paint {p} is not known (0 as authored, 1 line, 2 flat)"))),
    };
    let start = l.authored_offset as usize;
    let end = start.checked_add(l.authored_len as usize).filter(|e| *e <= pool.len()).ok_or_else(|| Fail::arg("a look's authored layers lie outside the name pool"))?;
    let names = pool.get(start..end).ok_or_else(|| Fail::arg("a look's authored layers do not start and end on characters"))?;
    let authored_layers = names.split('\0').filter(|n| !n.is_empty()).map(str::to_string).collect();
    let refraction = match l.refraction_layer {
        0 => None,
        n => {
            let layer = refractions.and_then(|d| d.description.layers.get(usize::from(n) - 1)).ok_or_else(|| Fail::arg(format!("a look's refraction names layer {} of a refraction description that has no such layer", n - 1)))?;
            Some(layer.refraction.clone().ok_or_else(|| Fail::arg(format!("layer {} of the refraction description has no refraction", n - 1)))?)
        }
    };
    Ok(SessionRenderOptions { include_background: l.include_background != 0, blend, opacity: l.opacity, paint, effects: l.effects != 0, authored_layers, refraction, ..default_look() })
}

/// #103. A panel shows a drawing (or two with a wipe between them) at a pixel size: `a` NULL shows
/// no drawing any more (the panel is hidden until it gets other content). ABI 1.5: a STEREO panel
/// (`a->stereo`): a pair of drawings, one per eye, or one drawing drawn per eye with the view
/// stepped sideways so its layers' parallax becomes depth (the comfort limit and the convention:
/// `codebrix_hmd_session::drawings`). `names` holds the looks'
/// authored layers, `dashes` their line paints' dash patterns, `refractions` (a CBDS blob, its
/// resources uploaded) the layers whose refractions the looks see the drawing through. A command.
///
/// # Safety
///
/// `s` live; `a` null or with its `size` set; `names` has `names_len` readable bytes (or is null
/// with 0); `dashes` has `dash_count` readable floats (or is null with 0); `refractions` has
/// `refractions_len` readable bytes (or is null with 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_panel_drawing_attach(
    s: *mut CbhmdSession,
    panel: u64,
    a: *const DrawingAttach,
    names: *const u8,
    names_len: u32,
    dashes: *const f32,
    dash_count: u32,
    refractions: *const u8,
    refractions_len: u64,
) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        if a.is_null() {
            session.panel_drawing_attach(Handle(panel), None)?;
            return Ok(status::OK);
        }
        // SAFETY: as above.
        let a = unsafe { read_in(a, "attach") }?;
        // SAFETY: as above.
        let pool = unsafe { text_in(names, names_len, "names") }?;
        let dashes: &[f32] = if dash_count == 0 {
            &[]
        } else if dashes.is_null() {
            return Err(Fail::arg(format!("dashes is null but its count is {dash_count}")));
        } else {
            // SAFETY: the caller's contract.
            unsafe { std::slice::from_raw_parts(dashes, dash_count as usize) }
        };
        // The looks' refractions: a description of their own. One that names LIVE pictures (water made from a picture
        // the application keeps writing) is kept whole, to be read again with the session's live pictures at each
        // redraw (the drawing thread); read here with stand-ins to check it.
        let (refractions, refraction_blob) = if refractions_len == 0 {
            (None, None)
        } else {
            // SAFETY: the caller's contract.
            let blob = unsafe { bytes_in(refractions, refractions_len, "refractions") }?;
            let (read, live) = services::read_for_session(blob, &codebrix_hmd_session::codebrix_hmd_animation::vr::FontSet::new()).map_err(Fail::arg)?;
            (Some(read), live.then(|| std::sync::Arc::<[u8]>::from(blob)))
        };
        let wipe = if a.second == 0 {
            None
        } else {
            if !(a.wipe_progress.is_finite() && a.wipe_softness.is_finite() && a.wipe_softness >= 0.0 && a.wipe_angle.is_finite() && a.wipe_center.x.is_finite() && a.wipe_center.y.is_finite()) {
                return Err(Fail::arg("the wipe's progress, angle, centre and softness must be finite (softness 0 or more)"));
            }
            let edge = match a.wipe_edge {
                0 => WipeEdge::Line { angle_degrees: a.wipe_angle },
                1 => WipeEdge::Circle { center: PointF::new(a.wipe_center.x, a.wipe_center.y) },
                e => return Err(Fail::arg(format!("wipe edge {e} is not known (0 line, 1 circle)"))),
            };
            Some((Handle(a.second), SessionWipe::new(a.wipe_progress.clamp(0.0, 1.0), edge, a.wipe_softness)))
        };
        let stereo = match a.stereo {
            0 => None,
            1 => Some(StereoSpec::Pair { right: Handle(a.right), right_second: (a.right_second != 0).then_some(Handle(a.right_second)), clocks_together: a.flags & 1 != 0 }),
            2 => Some(StereoSpec::Shift {
                separation: (a.flags & 2 == 0).then_some(a.eye_separation),
                viewing_distance: a.viewing_distance,
                max_disparity_degrees: match (a.flags & 4 != 0, a.max_disparity_deg) {
                    (true, _) => None,
                    (false, d) if d == 0.0 => Some(codebrix_hmd_session::drawings::DEFAULT_MAX_DISPARITY_DEGREES),
                    (false, d) => Some(d),
                },
            }),
            m => return Err(Fail::arg(format!("stereo {m} is not known (0 mono, 1 a pair of drawings, 2 one drawing shifted per eye)"))),
        };
        let spec = AttachSpec { drawing: Handle(a.drawing), wipe, width: a.width, height: a.height, look: look_in(&a.look, pool, dashes, refractions.as_ref())?, second_look: look_in(&a.second_look, pool, dashes, refractions.as_ref())?, refraction_blob, refraction_layers: [a.look.refraction_layer, a.second_look.refraction_layer], stereo };
        session.panel_drawing_attach(Handle(panel), Some(spec))?;
        Ok(status::OK)
    })
}

/// #103b (ABI 1.6). What a panel's stereo shift (one drawing drawn per eye) was last drawn with:
/// the separation asked for and applied, which limits applied, the largest disparities behind and
/// in front in degrees, the viewing distance, eye separation and drawing-unit size used. `frame` 0:
/// the panel shows no stereo shift, or it has not been drawn yet.
///
/// # Safety
///
/// `s` live; `out` with its `size` set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_panel_stereo_state(s: *mut CbhmdSession, panel: u64, out: *mut StereoState) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        let size = std::mem::size_of::<StereoState>() as u32;
        let state = match session.panel_stereo_state(Handle(panel))? {
            Some(st) => StereoState {
                size,
                limited: st.limited,
                frame: st.frame,
                requested: st.requested,
                applied: st.applied,
                behind_deg: st.behind_degrees,
                front_deg: st.front_degrees,
                viewing_distance: st.distance,
                eye_separation: st.eye_separation,
                metres_per_unit: st.metres_per_unit,
                max_disparity_deg: st.max_disparity_degrees,
            },
            None => StereoState { size, ..StereoState::default() },
        };
        // SAFETY: as above.
        unsafe { write_out(out, &state, "out") }?;
        Ok(status::OK)
    })
}

/// #105. A new, empty 2D drawing (a command; the handle is valid at once).
///
/// # Safety
///
/// `s` live; `out` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_drawing_create(s: *mut CbhmdSession, out: *mut u64) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let h = unsafe { session(s) }?.drawing_create()?;
        out_handle(out, h)?;
        Ok(status::OK)
    })
}

/// #105a. A drawing font (process-wide; no session): the bytes of a TrueType/OpenType file, the
/// name text asks for it by, and the axis values of a variable font. Released with
/// `cbhmd_destroy(NULL, font)`.
///
/// # Safety
///
/// `bytes` has `len` readable bytes; `name` has `name_len`; `variations` has `variation_count`
/// readable entries (or is null with 0); `out` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_drawing_font_create(bytes: *const u8, len: u32, name: *const u8, name_len: u32, variations: *const FontVariation, variation_count: u32, out: *mut u64) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let data = unsafe { bytes_in(bytes, u64::from(len), "bytes") }?.to_vec();
        // SAFETY: as above.
        let name = unsafe { text_in(name, name_len, "name") }?;
        let values = if variation_count == 0 {
            Vec::new()
        } else {
            if variations.is_null() {
                return Err(Fail::arg(format!("variations is null but its count is {variation_count}")));
            }
            // SAFETY: as above.
            unsafe { std::slice::from_raw_parts(variations, variation_count as usize) }.iter().map(|v| AnimFontVariation { tag: v.tag.to_le_bytes(), value: v.value }).collect()
        };
        let h = services::font_create(data, name, values).map_err(Fail::arg)?;
        out_handle(out, h)?;
        Ok(status::OK)
    })
}

/// #105b. Uploads (or replaces) a resource drawings name by the managed side's id (process-wide;
/// no session): a picture, an SVG or Lottie document, brushstroke records or brush tips. Read and
/// checked now; an SVG document's text uses `fonts` (drawing fonts) and the family `family`.
///
/// # Safety
///
/// `r` with its `size` set; `data` has `len` readable bytes; `fonts` has `font_count` readable
/// handles (or null with 0); `family` has `family_len` readable bytes (or null with 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_drawing_resource_set(r: *const DrawingResource, data: *const u8, len: u64, fonts: *const u64, font_count: u32, family: *const u8, family_len: u32) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let r = unsafe { read_in(r, "resource") }?;
        // SAFETY: as above.
        let bytes = unsafe { bytes_in(data, len, "data") }?;
        // SAFETY: as above.
        let handles = unsafe { font_handles(fonts, font_count) }?;
        // SAFETY: as above.
        let family = unsafe { text_in(family, family_len, "family") }?;
        let options = services::DocumentOptions {
            svg_features: r.svg_features,
            fonts: if handles.is_empty() { None } else { Some(font_set(&handles)?) },
            font_family: (!family.is_empty()).then(|| family.to_string()),
            lottie_max_repeater_copies: r.lottie_max_repeater_copies,
            lottie_draw_solid_layers: r.lottie_draw_solid_layers != 0,
        };
        services::resource_set(r.id, r.kind, r.flags, r.width, r.height, bytes, &options).map_err(Fail::arg)?;
        Ok(status::OK)
    })
}

/// #105c. Forgets an uploaded resource of a kind (`NOT_FOUND`: none of that kind has the id). Drawings
/// made with it keep it.
#[unsafe(no_mangle)]
pub extern "C" fn cbhmd_drawing_resource_release(kind: u32, id: u64) -> i32 {
    guard(|| {
        if services::resource_release(kind, id) {
            Ok(status::OK)
        } else {
            Err(Fail::new(status::NOT_FOUND, format!("no resource of kind {kind} has the id {id:#x}")))
        }
    })
}

/// #105d. Sends a LIVE picture (the managed `LivePicture` of id `id`) to this session, made (or made
/// again) with these pixels: straight RGBA8, rows top first, `width` x `height` x 4 bytes. Drawings
/// that name it show it; #105e writes change it in place without a new description. A command.
///
/// # Safety
///
/// `s` live; `rgba` has `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_drawing_live_set(s: *mut CbhmdSession, id: u64, width: u32, height: u32, rgba: *const u8, len: u64) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        // SAFETY: as above.
        let pixels = unsafe { bytes_in(rgba, len, "rgba") }?.to_vec();
        session.drawing_live_set(id, width, height, pixels)?;
        Ok(status::OK)
    })
}

/// #105e. Writes pixels into a region of a live picture sent to this session (a command): `rgba` holds
/// the region's rows (tight, `width` x 4 bytes each). Every drawing showing it is drawn again.
///
/// # Safety
///
/// `s` live; `region` readable; `rgba` has `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_drawing_live_write(s: *mut CbhmdSession, id: u64, region: *const crate::types::PixelRect, rgba: *const u8, len: u64) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        if region.is_null() {
            return Err(Fail::arg("region is null"));
        }
        // SAFETY: as above.
        let r = unsafe { region.read_unaligned() };
        // SAFETY: as above.
        let pixels = unsafe { bytes_in(rgba, len, "rgba") }?.to_vec();
        session.drawing_live_write(id, [r.x, r.y, r.width, r.height], pixels)?;
        Ok(status::OK)
    })
}

/// #105f. Lets go of a live picture sent to this session (a command).
///
/// # Safety
///
/// `s` live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_drawing_live_release(s: *mut CbhmdSession, id: u64) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        unsafe { session(s) }?.drawing_live_release(id)?;
        Ok(status::OK)
    })
}

/// #106. Commits a drawing's whole description (a CBDS blob, read now on the calling thread with
/// the uploaded resources and the drawing fonts `fonts`); the frame loop makes it into the drawing
/// (a command). The clock is kept; a fixed clock takes the description's time.
///
/// # Safety
///
/// `s` live; `cbds` has `len` readable bytes; `fonts` has `font_count` handles (or null with 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_drawing_scene_set(s: *mut CbhmdSession, drawing: u64, cbds: *const u8, len: u64, fonts: *const u64, font_count: u32) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        // SAFETY: as above.
        let blob = unsafe { bytes_in(cbds, len, "cbds") }?;
        // SAFETY: as above.
        let handles = unsafe { font_handles(fonts, font_count) }?;
        session.drawing_scene_set(Handle(drawing), blob, &handles)?;
        Ok(status::OK)
    })
}

/// #107. Changes a drawing's clock (a command): `mask` bits 1 fixed at `time`, 2 a playback over
/// `duration` at `frames_per_second`, 4 speed, 8 looping, 16 largest step, 32 seek to `time`, 64
/// play (`playing`) or pause.
///
/// # Safety
///
/// `s` live; `c` with its `size` set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_drawing_clock_set(s: *mut CbhmdSession, drawing: u64, c: *const DrawingClock) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        // SAFETY: as above.
        let c = unsafe { read_in(c, "clock") }?;
        let change = ClockChange { mask: c.mask, time: c.time, playing: c.playing != 0, speed: c.speed, looping: c.looping != 0, max_step: c.max_step, duration: c.duration, frames_per_second: c.frames_per_second };
        session.drawing_clock_set(Handle(drawing), change)?;
        Ok(status::OK)
    })
}

/// #108. A drawing's clock as the last frame left it (flags 8 clear: no frame has run since the
/// drawing was made).
///
/// # Safety
///
/// `s` live; `out` with its `size` set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_drawing_clock_read(s: *mut CbhmdSession, drawing: u64, out: *mut DrawingClockState) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        let c = session.drawing_clock(Handle(drawing))?;
        let state = match c {
            Some(c) => DrawingClockState { size: std::mem::size_of::<DrawingClockState>() as u32, flags: u32::from(c.playback) | (u32::from(c.playing) << 1) | (u32::from(c.at_end) << 2) | 8, time: c.time, frame: c.frame, redraws: c.redraws },
            None => DrawingClockState { size: std::mem::size_of::<DrawingClockState>() as u32, ..DrawingClockState::default() },
        };
        // SAFETY: as above.
        unsafe { write_out(out, &state, "out") }?;
        Ok(status::OK)
    })
}

/// The GPU of a render: the session's when one is given and its GPU is up, else the library's own.
fn render_gpu(s: Option<&Session>) -> Result<codebrix_hmd_session::codebrix_hmd_gpu::GpuContext, Fail> {
    if let Some(g) = s.and_then(|s| s.gpu_context()) {
        return Ok(g);
    }
    services::service_gpu().map_err(|m| Fail::new(status::GPU, m))
}

/// #109. Renders a description (a CBDS blob read with the uploaded resources and `fonts`) at its
/// time and WAITS for the GPU: `what` 0 straight-alpha sRGB RGBA8 pixels (width x height x 4
/// bytes), 1 a mask by `meaning` as f32 values (width x height x 4 bytes); `layer` (UTF-8, empty for
/// all) draws one layer alone. On the GPU of session `s` (null: the library's own, made at the first
/// such call). Slow: for exports and tests.
///
/// # Safety
///
/// `s` null or live; `cbds` has `len` readable bytes; `fonts` has `font_count` handles (or null with
/// 0); `r` with its `size` set; `layer` has `layer_len` readable bytes (or null with 0); `out` has
/// `cap` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_drawing_render(s: *mut CbhmdSession, cbds: *const u8, len: u64, fonts: *const u64, font_count: u32, r: *const DrawingRender, layer: *const u8, layer_len: u32, out: *mut u8, cap: u64) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = if s.is_null() { None } else { Some(unsafe { session(s) }?) };
        // SAFETY: as above.
        let blob = unsafe { bytes_in(cbds, len, "cbds") }?;
        // SAFETY: as above.
        let handles = unsafe { font_handles(fonts, font_count) }?;
        // SAFETY: as above.
        let r = unsafe { read_in(r, "render") }?;
        // SAFETY: as above.
        let layer = unsafe { text_in(layer, layer_len, "layer") }?;
        let need = u64::from(r.width) * u64::from(r.height) * 4;
        if out.is_null() || cap < need {
            return Err(Fail::new(status::BUFFER_TOO_SMALL, format!("the buffer holds {cap} bytes; the render needs {need}")));
        }
        let set = font_set(&handles)?;
        let read = services::read_description(blob, &set).map_err(Fail::arg)?;
        let request = services::RenderRequest { width: r.width, height: r.height, what: r.what, meaning: r.meaning, include_background: r.include_background != 0, safe_area_overlay: r.safe_area_overlay != 0, debug_overlay: r.debug_overlay != 0, layer: (!layer.is_empty()).then(|| layer.to_string()) };
        let gpu = render_gpu(session)?;
        let bytes = services::render_drawing(&gpu, read, &set, &request).map_err(|m| Fail::new(if m.starts_with("no GPU") { status::GPU } else { status::INVALID_ARGUMENT }, m))?;
        // SAFETY: `bytes.len() == need <= cap` writable bytes at `out`.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), out, bytes.len().min(cap as usize)) };
        Ok(status::OK)
    })
}

/// #110. Text (session-free): a text request in, its answer out (line shaping, layout of styled
/// runs, missing characters, measuring), with the drawing fonts the request names.
///
/// # Safety
///
/// `request` has `len` readable bytes; `out` has `cap` writable bytes (or null with 0); `out_len`
/// writable or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_drawing_text(request: *const u8, len: u32, out: *mut u8, cap: u32, out_len: *mut u32) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let request = unsafe { bytes_in(request, u64::from(len), "request") }?;
        // SAFETY: as above.
        unsafe { answer(request_hash(&[b"text", request]), || services::text_service(request), out, cap, out_len) }
    })
}

/// #111. Geometry (session-free): a geometry request in (combine, stroke outline, inflate,
/// simplify), one geometry out.
///
/// # Safety
///
/// As #110.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_geometry(request: *const u8, len: u32, out: *mut u8, cap: u32, out_len: *mut u32) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let request = unsafe { bytes_in(request, u64::from(len), "request") }?;
        // SAFETY: as above.
        unsafe { answer(request_hash(&[b"geometry", request]), || services::geometry_service(request), out, cap, out_len) }
    })
}

/// #121. The hard-edged ownership map of a description at its time (session-free; CPU): the
/// answer's layout is in the format specification. `layer` (UTF-8, empty for all) maps one layer.
///
/// # Safety
///
/// `cbds` has `len` readable bytes; `fonts` has `font_count` handles (or null with 0); `layer` has
/// `layer_len` readable bytes (or null with 0); `out` has `cap` writable bytes (or null with 0);
/// `out_len` writable or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_drawing_ownership_map(cbds: *const u8, len: u64, fonts: *const u64, font_count: u32, layer: *const u8, layer_len: u32, width: u32, height: u32, out: *mut u8, cap: u32, out_len: *mut u32) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let blob = unsafe { bytes_in(cbds, len, "cbds") }?;
        // SAFETY: as above.
        let handles = unsafe { font_handles(fonts, font_count) }?;
        // SAFETY: as above.
        let layer = unsafe { text_in(layer, layer_len, "layer") }?;
        let key = request_hash(&[b"ownership", blob, &width.to_le_bytes(), &height.to_le_bytes(), layer.as_bytes(), &handles.iter().flat_map(|h| h.0.to_le_bytes()).collect::<Vec<u8>>()]);
        let make = || -> Result<Vec<u8>, String> {
            let set = services::font_set(&handles)?;
            let read = services::read_description(blob, &set)?;
            services::ownership_map(read, &set, width, height, (!layer.is_empty()).then_some(layer))
        };
        // SAFETY: as above.
        unsafe { answer(key, make, out, cap, out_len) }
    })
}

/// #113a. An SVG document's facts or its animations at a time (session-free): an SVG request in
/// (the format specification), its answer out.
///
/// # Safety
///
/// As #110.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_svg_info(request: *const u8, len: u32, out: *mut u8, cap: u32, out_len: *mut u32) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let request = unsafe { bytes_in(request, u64::from(len), "request") }?;
        // SAFETY: as above.
        unsafe { answer(request_hash(&[b"svg", request]), || services::svg_service(request), out, cap, out_len) }
    })
}

/// #113b. Where a part of an SVG element of a description (a CBDS blob read with the uploaded
/// resources and `fonts`) is drawn at the description's time (session-free; CPU): `out` x, y,
/// width, height in drawing units, `found` 0 when the element is not an SVG document or the part
/// draws nothing.
///
/// # Safety
///
/// `cbds` has `len` readable bytes; `fonts` has `font_count` handles (or null with 0); `part` has
/// `part_len` readable bytes; `out` has 4 writable floats; `found` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_svg_part_bounds(cbds: *const u8, len: u64, fonts: *const u64, font_count: u32, element: u32, part: *const u8, part_len: u32, out: *mut f32, found: *mut u8) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let blob = unsafe { bytes_in(cbds, len, "cbds") }?;
        // SAFETY: as above.
        let handles = unsafe { font_handles(fonts, font_count) }?;
        // SAFETY: as above.
        let part = unsafe { text_in(part, part_len, "part") }?;
        if out.is_null() || found.is_null() {
            return Err(Fail::arg("out and found must not be null"));
        }
        let set = font_set(&handles)?;
        let read = services::read_description(blob, &set).map_err(Fail::arg)?;
        let bounds = services::svg_part_bounds(read, &set, element, part).map_err(Fail::arg)?;
        let r = bounds.unwrap_or(codebrix_hmd_session::codebrix_hmd_animation::RectangleF::new(0.0, 0.0, 0.0, 0.0));
        // SAFETY: the caller's contract (4 floats and a byte).
        unsafe {
            out.write(r.x);
            out.add(1).write(r.y);
            out.add(2).write(r.width);
            out.add(3).write(r.height);
            found.write(u8::from(bounds.is_some()));
        }
        Ok(status::OK)
    })
}

/// #115a. The warnings of reading a Lottie document (session-free): its JSON and options in; a u32
/// count, then each warning's kind name and message (strings) out.
///
/// # Safety
///
/// `json` has `len` readable bytes; `out`, `cap`, `out_len` as #110.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_lottie_warnings(json: *const u8, len: u32, max_repeater_copies: u32, draw_solid_layers: u8, out: *mut u8, cap: u32, out_len: *mut u32) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let text = unsafe { text_in(json, len, "json") }?;
        let key = request_hash(&[b"lottie", text.as_bytes(), &max_repeater_copies.to_le_bytes(), &[draw_solid_layers]]);
        // SAFETY: as above.
        unsafe { answer(key, || services::lottie_warnings(text, max_repeater_copies, draw_solid_layers != 0), out, cap, out_len) }
    })
}

/// #120a. The edge strength of a picture, 0..1 (session-free; the painting planner's detail map from a
/// picture's edges): straight RGBA8 `width` x `height` in, as many f32 values out.
///
/// # Safety
///
/// `rgba` has `len` readable bytes; `out` has room for `cap` floats.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_detail_from_edges(rgba: *const u8, len: u64, width: u32, height: u32, smoothing: f32, full_detail_percentile: f32, out: *mut f32, cap: u64) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let pixels = unsafe { bytes_in(rgba, len, "rgba") }?;
        let need = u64::from(width) * u64::from(height);
        if out.is_null() || cap < need {
            return Err(Fail::new(status::BUFFER_TOO_SMALL, format!("the buffer holds {cap} values; {need} are needed")));
        }
        let bytes = services::detail_from_edges(pixels, width, height, smoothing, full_detail_percentile).map_err(Fail::arg)?;
        // SAFETY: `out` has room for `cap` floats (the caller's contract).
        unsafe { copy_floats_out(&bytes, out, cap) }?;
        Ok(status::OK)
    })
}

/// Copies little-endian f32 values (`bytes`) into the caller's buffer of `cap` floats, bounded by
/// that capacity: more values than `cap` is BUFFER_TOO_SMALL naming the count needed (as every
/// other answer of this interface reports it), never a write past the buffer. (#120a copied
/// `bytes.len()` bytes on the assumption that the service always answers exactly
/// `width * height` values; the bound no longer rests on that assumption.)
///
/// # Safety
///
/// `out` is null or has room for `cap` floats.
unsafe fn copy_floats_out(bytes: &[u8], out: *mut f32, cap: u64) -> Outcome {
    let values = (bytes.len() / 4) as u64;
    if bytes.len() % 4 != 0 {
        return Err(Fail::new(status::INTERNAL, format!("an answer of {} bytes is not whole f32 values", bytes.len())));
    }
    if out.is_null() || values > cap {
        return Err(Fail::new(status::BUFFER_TOO_SMALL, format!("the buffer holds {cap} values; {values} are needed")));
    }
    // SAFETY: `values` <= `cap` floats are writable at `out`.
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), out as *mut u8, bytes.len()) };
    Ok(status::OK)
}


/// Destroys a drawing font (#13 with a null session).
pub(crate) fn destroy_drawing_font(h: u64) -> Outcome {
    if Handle(h).kind() == Some(HandleKind::DrawingFont) && services::font_destroy(Handle(h)) {
        Ok(status::OK)
    } else {
        Err(Fail::new(status::INVALID_HANDLE, format!("{h:#x} is not a live drawing font")))
    }
}

/// #121a. The process's 2D objects held natively now (for leak checks; no session): retained
/// drawings alive (every session's and the services'), the sessions' drawing-thread parts alive and
/// those ever let go without being dropped (0 expected), drawing fonts, uploaded resources, and
/// whether the services' own GPU device exists. `out->size` is set by the caller (as many bytes are
/// written).
///
/// # Safety
///
/// `out` writable with its `size` set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_drawing_debug_counts(out: *mut DrawingCounts) -> i32 {
    guard(|| {
        let (drawings, bound, leaked) = codebrix_hmd_session::drawings::debug_counts();
        let (fonts, resources, gpu) = services::debug_counts();
        let counts = DrawingCounts {
            size: std::mem::size_of::<DrawingCounts>() as u32,
            pad: 0,
            drawings_alive: drawings as u64,
            bound_parts_alive: bound as u64,
            bound_parts_leaked: leaked as u64,
            drawing_fonts: fonts as u64,
            resources: resources as u64,
            service_gpu: u8::from(gpu),
            pad2: [0; 7],
        };
        // SAFETY: the caller's contract.
        unsafe { write_out(out, &counts, "out") }?;
        Ok(status::OK)
    })
}

#[cfg(test)]
mod copy_out_tests {
    use super::*;

    fn status_of(o: Outcome) -> (i32, String) {
        match o {
            Ok(code) => (code, String::new()),
            Err(f) => (f.code, f.message),
        }
    }

    #[test]
    fn copying_floats_out_never_passes_the_callers_capacity() {
        let bytes: Vec<u8> = [1.0f32, 2.0, 3.0].iter().flat_map(|v| v.to_le_bytes()).collect();
        let mut buf = [0f32; 4];
        // SAFETY: four floats are writable.
        assert_eq!(status_of(unsafe { copy_floats_out(&bytes, buf.as_mut_ptr(), 4) }).0, status::OK);
        assert_eq!(&buf, &[1.0, 2.0, 3.0, 0.0]);
        // An answer longer than the buffer: refused with the count, nothing written.
        let mut small = [9f32; 2];
        // SAFETY: two floats are writable.
        let (code, message) = status_of(unsafe { copy_floats_out(&bytes, small.as_mut_ptr(), 2) });
        assert_eq!(code, status::BUFFER_TOO_SMALL);
        assert!(message.contains("3 are needed"), "{message}");
        assert_eq!(small, [9.0, 9.0]);
        // SAFETY: null is refused before any write.
        assert_eq!(status_of(unsafe { copy_floats_out(&bytes, std::ptr::null_mut(), 8) }).0, status::BUFFER_TOO_SMALL);
    }
}
