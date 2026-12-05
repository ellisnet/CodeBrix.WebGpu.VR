//! The C functions added in ABI 1.2, numbered as in the header's function list:
//! animated textures (#42, #42a), material textures (#45), morph weights (#54), published
//! level-of-detail states (#60), local lights (#68), shadows (#69), environments (#70, #71,
//! #71a), bloom (#78), glow layers (#81, #81a, #82), particle systems (#83-87), water (#88-95),
//! panels showing sprite lists and textures (#101, #102) and ray casts (#104). The rules of the
//! crate documentation apply to every one; the structs are in [`crate::types_effects`].

use std::sync::Arc;

use codebrix_hmd_session::codebrix_hmd_graphics as g;
use codebrix_hmd_session::codebrix_hmd_graphics::glam::{Vec2 as GVec2, Vec3 as GVec3};
use codebrix_hmd_session::commands::{SpriteItem, SpriteSpec};
use codebrix_hmd_session::scene::{EffectCommand, ParticleConfig, SceneCommand, WaterSurfaceSpec, WaveDisturbance};
use codebrix_hmd_session::{Command, Handle, HandleKind, Session};

use crate::scene_api::{MAX_TEXTURE_SIDE, finite, v3};
use crate::types::{Vec2, Vec3};
use crate::types_effects::*;
use crate::types_scene::ImageDesc;
use crate::{CbhmdSession, Fail, bytes_in, guard, handle, read_in, session, status, write_out};

fn effect(session: &Session, command: EffectCommand) -> Result<(), Fail> {
    session.scene_command(SceneCommand::Effect(Box::new(command)))?;
    Ok(())
}

fn create_effect(session: &Session, kind: HandleKind, make: impl FnOnce(Handle) -> EffectCommand) -> Result<Handle, Fail> {
    Ok(session.create(kind, |h| Command::Scene(Box::new(SceneCommand::Effect(Box::new(make(h))))))?)
}

fn v2(v: Vec2) -> GVec2 {
    GVec2::new(v.x, v.y)
}

fn color4(v: Vec3) -> g::Color4 {
    g::Color4::new(v.x, v.y, v.z, 1.0)
}

fn loop_mode_in(m: u32) -> Result<g::AnimationLoopMode, Fail> {
    match m {
        0 => Ok(g::AnimationLoopMode::Loop),
        1 => Ok(g::AnimationLoopMode::PingPong),
        2 => Ok(g::AnimationLoopMode::Once),
        _ => Err(Fail::arg(format!("loop mode {m} must be 0 (loop), 1 (ping-pong) or 2 (once)"))),
    }
}

fn blend_in(b: u32) -> Result<g::GlowBlend, Fail> {
    match b {
        0 => Ok(g::GlowBlend::Additive),
        1 => Ok(g::GlowBlend::Transparent),
        _ => Err(Fail::arg(format!("blend {b} must be 0 (additive) or 1 (transparent)"))),
    }
}

/// Writes a fixed-size output struct (one without a `size` field).
///
/// # Safety
///
/// `p` is null or points to a writable `T`.
unsafe fn write_fixed<T: Copy>(p: *mut T, value: T, what: &str) -> Result<(), Fail> {
    if p.is_null() {
        return Err(Fail::arg(format!("{what} is null")));
    }
    // SAFETY: the caller's contract.
    unsafe { p.write_unaligned(value) };
    Ok(())
}

fn out_handle(out: *mut u64, h: Handle) -> Result<(), Fail> {
    if out.is_null() {
        return Err(Fail::arg("out is null"));
    }
    // SAFETY: checked above; the caller's contract.
    unsafe { out.write(h.0) };
    Ok(())
}

fn optional(h: u64, kind: HandleKind, session: &Session) -> Result<Option<Handle>, Fail> {
    if h == 0 {
        return Ok(None);
    }
    session.check(handle(h), kind)?;
    Ok(Some(handle(h)))
}

/// A slice of `count` records at `p` (null with 0 is the empty slice).
///
/// # Safety
///
/// `p` has `count` readable records (or is null with 0).
unsafe fn records<'a, T>(p: *const T, count: u32, what: &str) -> Result<&'a [T], Fail> {
    if count == 0 {
        return Ok(&[]);
    }
    if p.is_null() {
        return Err(Fail::arg(format!("{what} is null")));
    }
    // SAFETY: the caller's contract.
    Ok(unsafe { std::slice::from_raw_parts(p, count as usize) })
}

// ---------------------------------------------------------------------------------------
// Textures, models, instances (#42, #42a, #45, #54, #60)
// ---------------------------------------------------------------------------------------

/// #42. An ANIMATED texture: `frame_count` RGBA8 frames of `frame`'s size back to back (each
/// `stride * height` bytes), shown for `durations_s` seconds each, looping as `loop_mode` says
/// (0 loop, 1 ping-pong, 2 once). The handle is a TEXTURE's: usable wherever a texture is
/// (materials, grounds, particles, panels, sprites); its picture follows the session's clock
/// from the frame the command is applied in. Every frame is uploaded once when it is applied (a
/// large animation costs that frame some milliseconds); a frame change is one GPU copy.
///
/// # Safety
///
/// `s` live; `frame` with its `size`; `pixels` has `len` bytes; `durations_s` has
/// `frame_count` floats; `out` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_animated_texture_create(s: *mut CbhmdSession, frame: *const ImageDesc, frame_count: u32, pixels: *const u8, len: u64, durations_s: *const f32, loop_mode: u32, out: *mut u64) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        // SAFETY: as above.
        let d = unsafe { read_in(frame, "frame") }?;
        if d.format != 0 {
            return Err(Fail::new(status::UNSUPPORTED, format!("texture format {} is not supported by this build (0: RGBA8)", d.format)));
        }
        if !(1..=MAX_TEXTURE_SIDE).contains(&d.width) || !(1..=MAX_TEXTURE_SIDE).contains(&d.height) || frame_count == 0 {
            return Err(Fail::arg(format!("{} frames of {} x {}: each side must be 1..={MAX_TEXTURE_SIDE}, at least one frame", frame_count, d.width, d.height)));
        }
        let row = d.width as usize * 4;
        let stride = if d.stride == 0 { row } else { d.stride as usize };
        if stride < row {
            return Err(Fail::arg(format!("stride {stride} is less than a row ({row} bytes)")));
        }
        let frame_bytes = stride * d.height as usize;
        let needed = frame_bytes as u64 * u64::from(frame_count);
        if len < needed {
            return Err(Fail::arg(format!("{len} bytes of pixels; {needed} are needed for {frame_count} frames")));
        }
        // SAFETY: as above.
        let bytes = unsafe { bytes_in(pixels, needed, "pixels") }?;
        let mut packed = Vec::with_capacity(row * d.height as usize * frame_count as usize);
        for f in 0..frame_count as usize {
            for y in 0..d.height as usize {
                let at = f * frame_bytes + y * stride;
                packed.extend_from_slice(&bytes[at..at + row]);
            }
        }
        // SAFETY: as above.
        let durations = unsafe { records(durations_s, frame_count, "durations_s") }?;
        if durations.iter().any(|t| !t.is_finite() || *t <= 0.0) {
            return Err(Fail::arg("every frame's duration must be above 0 seconds"));
        }
        let options = g::AnimatedTextureOptions {
            loop_mode: loop_mode_in(loop_mode)?,
            srgb: d.color_space == 0,
            mipmaps: d.mipmaps != 0,
            premultiply_alpha: d.premultiply != 0,
            frame_durations: durations.iter().map(|t| f64::from(*t)).collect(),
            label: Some("animated texture".to_string()),
            ..g::AnimatedTextureOptions::default()
        };
        let (width, height) = (d.width, d.height);
        let frames: Arc<[u8]> = Arc::from(packed);
        let h = create_effect(session, HandleKind::Texture, |handle| EffectCommand::AnimatedTextureCreate { handle, width, height, frames, options: Box::new(options) })?;
        out_handle(out, h)?;
        Ok(status::OK)
    })
}

/// #42a. An animated texture's loop mode, and (`restart`) showing it from its first frame again
/// from the frame this is applied in.
///
/// # Safety
///
/// `s` live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_animated_texture_loop_set(s: *mut CbhmdSession, texture: u64, loop_mode: u32, restart: u8) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        session.check(handle(texture), HandleKind::Texture)?;
        effect(session, EffectCommand::AnimatedTextureLoop { handle: handle(texture), loop_mode: loop_mode_in(loop_mode)?, restart: restart != 0 })?;
        Ok(status::OK)
    })
}

/// #45. Puts a texture (an ordinary, animated or text texture) into slot `kind` (0 base colour,
/// 1 metallic-roughness, 2 normal, 3 occlusion, 4 emissive) of material `material` of a model,
/// for every instance of it; `texture` 0 puts the model's own texture back. Colour slots want
/// an sRGB texture, data slots a linear one. A normal map or an occlusion texture put into an
/// empty slot switches that shading on.
///
/// # Safety
///
/// `s` live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_model_material_texture_set(s: *mut CbhmdSession, model: u64, material: i32, kind: u32, texture: u64) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        session.check(handle(model), HandleKind::Model)?;
        if material < 0 {
            return Err(Fail::arg(format!("material {material} must be 0 or more")));
        }
        let kind = match kind {
            0 => g::ModelTextureKind::BaseColor,
            1 => g::ModelTextureKind::MetallicRoughness,
            2 => g::ModelTextureKind::Normal,
            3 => g::ModelTextureKind::Occlusion,
            4 => g::ModelTextureKind::Emissive,
            k => return Err(Fail::arg(format!("texture kind {k} must be 0 to 4"))),
        };
        let texture = optional(texture, HandleKind::Texture, session)?;
        session.scene_command(SceneCommand::ModelTexture { model: handle(model), material: material as usize, kind, texture })?;
        Ok(status::OK)
    })
}

/// #54. Morph weights of node `node`'s mesh on a model instance, from target `first_target` on:
/// they REPLACE what the clips and the defaults give that node, every frame, until cleared
/// (`count` 0 clears the node's; `node` -1 clears every node's). Waits for the model like an
/// animation command.
///
/// # Safety
///
/// `s` live; `weights` has `count` floats (or is null with 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_instance_morph_weights_set(s: *mut CbhmdSession, inst: u64, node: i32, first_target: u32, weights: *const f32, count: u32) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        session.check(handle(inst), HandleKind::ModelInstance)?;
        // SAFETY: as above.
        let w = unsafe { records(weights, count, "weights") }?;
        finite(w, "the weights")?;
        let node = if node < 0 { None } else { Some(node as usize) };
        session.scene_command(SceneCommand::MorphWeights { handle: handle(inst), node, first: first_target as usize, weights: w.to_vec() })?;
        Ok(status::OK)
    })
}

/// #60. What a level-of-detail instance drew in the last frame: kind 0 not drawn, 1 culled, 2
/// beyond its cut-off (or the draw distance), 3 `level` whole, 4 fading (`level` out,
/// `next_level` in - -1 at the final cut-off - `progress` 0..1 in steps of 1/64); `frame` the
/// frame it belongs to.
///
/// # Safety
///
/// `s` live; `out` writable; `frame` writable or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_lod_state_read(s: *mut CbhmdSession, lod: u64, out: *mut LodState, frame: *mut u64) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        let (f, state) = session.lod_state(handle(lod))?;
        let o = match state {
            g::LodState::NotDrawn => LodState { kind: 0, level: -1, next_level: -1, progress: 0.0 },
            g::LodState::Culled => LodState { kind: 1, level: -1, next_level: -1, progress: 0.0 },
            g::LodState::BeyondCutOff => LodState { kind: 2, level: -1, next_level: -1, progress: 0.0 },
            g::LodState::Whole(l) => LodState { kind: 3, level: l as i32, next_level: -1, progress: 0.0 },
            g::LodState::Fading { level, next, progress } => LodState { kind: 4, level: level as i32, next_level: next.map_or(-1, |n| n as i32), progress },
        };
        // SAFETY: as above.
        unsafe { write_fixed(out, o, "out") }?;
        if !frame.is_null() {
            // SAFETY: as above.
            unsafe { frame.write(f) };
        }
        Ok(status::OK)
    })
}

// ---------------------------------------------------------------------------------------
// Lights, shadows, environments, post (#68-71, #71a, #78, #95)
// ---------------------------------------------------------------------------------------

/// #68. The local lights (replaces the list): point lights (kind 0) and spotlights (1) with the
/// inverse-square falloff eased to zero at `range` and a smooth cone. Up to 16 are shaded each
/// frame (fewer when extra directional lights take places), chosen by importance from between
/// the eyes; up to four spotlights with `casts_shadows` cast shadows while spot shadows are on
/// (#69). COST on the development GPU (both eyes): four lights about 1.7 ms, sixteen about
/// 6.4 ms (mostly the ground); an empty list costs nothing.
///
/// # Safety
///
/// `s` live; `lights` has `count` records (or is null with 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_local_lights_set(s: *mut CbhmdSession, lights: *const LocalLight, count: u32) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        // SAFETY: as above.
        let list = unsafe { records(lights, count, "lights") }?;
        let mut out = Vec::with_capacity(list.len());
        for (i, l) in list.iter().enumerate() {
            finite(&[l.position.x, l.position.y, l.position.z, l.direction.x, l.direction.y, l.direction.z, l.color.x, l.color.y, l.color.z, l.intensity, l.inner_angle, l.outer_angle], &format!("local light {i}"))?;
            if l.range.is_nan() || l.range <= 0.0 {
                return Err(Fail::arg(format!("local light {i}'s range {} must be above 0 (infinity for none)", l.range)));
            }
            out.push(match l.kind {
                0 => g::LocalLight::Point(g::PointLight::new(v3(l.position), color4(l.color), l.intensity, l.range)),
                1 => g::LocalLight::Spot(g::SpotLight::new(v3(l.position), v3(l.direction), color4(l.color), l.intensity, l.range, l.inner_angle, l.outer_angle).with_shadows(l.casts_shadows != 0)),
                k => return Err(Fail::arg(format!("local light {i}'s kind {k} must be 0 (point) or 1 (spot)"))),
            });
        }
        effect(session, EffectCommand::LocalLights(out))?;
        Ok(status::OK)
    })
}

/// #69. The shadows (off by default; nothing of them runs while off). The SUN's cascades
/// (`cascades` 1..4) are fitted to both eyes' views out to `cascade_reach` metres (not a positive
/// finite number: as far as the region reaches, 30 m without one). Every other field of `sun`
/// reaches the renderer too (see `shadow_settings_in` and its test): the region box
/// `region_min`/`region_max` (an empty or inverted box, all zeros included, is no region),
/// `strength` and `split_weight` (clamped to 0..1) and `cascade_blend` (clamped to 0..0.5); a
/// strength, split weight or blend that is not finite is refused. SPOTLIGHT shadows are on with
/// a non-null `spot` (for the spotlights with `casts_shadows`). Both share one map size (the
/// sun's when it casts, else the spotlights'), clamped to 512..4096 and rounded up to a power of
/// two; `softness` 1 (hard), 4 (2 x 2) or 9 (3 x 3) filtered samples (other counts round down:
/// 9 or more is 3 x 3, 4 to 8 is 2 x 2). COST on the development GPU: a simple scene about
/// 1.8 ms, the dense forest about 7.7 ms at 3 x 2048 2x2 (about 2.7 ms with 2 x 1024, hard,
/// over 20 m).
///
/// # Safety
///
/// `s` live; `sun` and `spot` null or with their `size`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_shadows_set(s: *mut CbhmdSession, sun: *const SunShadows, spot: *const SpotShadows) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        // SAFETY: as above.
        let sun = if sun.is_null() { None } else { Some(unsafe { read_in(sun, "sun") }?) };
        // SAFETY: as above.
        let spot = if spot.is_null() { None } else { Some(unsafe { read_in(spot, "spot") }?) };
        let settings = shadow_settings_in(sun, spot)?;
        effect(session, EffectCommand::Shadows(settings))?;
        Ok(status::OK)
    })
}

/// The renderer's shadow settings from #69's structs (null: that kind off).
pub(crate) fn shadow_settings_in(sun: Option<SunShadows>, spot: Option<SpotShadows>) -> Result<g::ShadowSettings, Fail> {
    let mut settings = g::ShadowSettings::default();
    let softness = |samples: u32| if samples >= 9 { 3 } else if samples >= 4 { 2 } else { 1 };
    let size = |texels: u32| texels.clamp(512, 4096).next_power_of_two().min(4096);
    let unit = |v: f32, name: &str| if v.is_finite() { Ok(v.clamp(0.0, 1.0)) } else { Err(Fail::arg(format!("{name} {v}: 0 to 1"))) };
    if let Some(spot) = spot {
        settings.spots = true;
        settings.map_size = size(spot.map_size.max(512));
        settings.softness = softness(spot.softness);
        settings.spot_strength = unit(spot.strength, "spot strength")?;
    }
    if let Some(sun) = sun.filter(|s| s.enabled != 0) {
        if !(1..=4).contains(&sun.cascades) {
            return Err(Fail::arg(format!("{} cascades: 1 to 4", sun.cascades)));
        }
        settings.sun = true;
        settings.sun_cascades = sun.cascades;
        // Not a positive number: as far as the region (30 m without one).
        settings.sun_distance = if sun.cascade_reach.is_finite() && sun.cascade_reach > 0.0 { sun.cascade_reach } else { f32::INFINITY };
        settings.map_size = size(sun.map_size.max(512));
        settings.softness = softness(sun.softness);
        settings.sun_strength = unit(sun.strength, "strength")?;
        settings.split_weight = unit(sun.split_weight, "split weight")?;
        settings.cascade_blend = if sun.cascade_blend.is_finite() { sun.cascade_blend.clamp(0.0, 0.5) } else { return Err(Fail::arg(format!("cascade blend {}: 0 to 0.5", sun.cascade_blend))) };
        let (lo, hi) = (v3(sun.region_min), v3(sun.region_max));
        // An empty box (every corner zero, or a highest below a lowest) is no region.
        settings.sun_region = if hi.cmpgt(lo).all() && lo.is_finite() && hi.is_finite() { Some((lo, hi)) } else { None };
    }
    Ok(settings)
}

#[cfg(test)]
mod shadow_tests {
    use super::{SpotShadows, SunShadows, shadow_settings_in};
    use crate::types::Vec3;

    fn sun() -> SunShadows {
        SunShadows {
            size: size_of::<SunShadows>() as u32,
            enabled: 1,
            pad: [0; 3],
            map_size: 2048,
            cascades: 2,
            region_min: Vec3 { x: -10.0, y: -10.0, z: -10.0 },
            region_max: Vec3 { x: 10.0, y: 10.0, z: 10.0 },
            softness: 9,
            strength: 0.6,
            cascade_reach: f32::INFINITY,
            split_weight: 0.7,
            cascade_blend: 0.1,
        }
    }

    #[test]
    fn every_sun_field_reaches_the_renderer() {
        let s = shadow_settings_in(Some(sun()), Some(SpotShadows { size: 16, map_size: 1024, softness: 4, strength: 0.25 })).unwrap_or_else(|_| panic!("valid settings"));
        assert!(s.sun && s.spots);
        assert_eq!((s.sun_cascades, s.map_size, s.softness), (2, 2048, 3));
        assert_eq!((s.sun_strength, s.split_weight, s.cascade_blend, s.spot_strength), (0.6, 0.7, 0.1, 0.25));
        assert!(s.sun_distance.is_infinite(), "an infinite reach is the region's");
        let (lo, hi) = s.sun_region.unwrap();
        assert_eq!((lo.x, hi.z), (-10.0, 10.0));
    }

    #[test]
    fn an_empty_region_is_no_bound_and_bad_values_are_refused() {
        let mut v = sun();
        v.region_min = Vec3 { x: 0.0, y: 0.0, z: 0.0 };
        v.region_max = Vec3 { x: 0.0, y: 0.0, z: 0.0 };
        v.cascade_reach = 20.0;
        v.cascade_blend = 0.9;
        let s = shadow_settings_in(Some(v), None).unwrap_or_else(|_| panic!("valid settings"));
        assert!(s.sun_region.is_none() && !s.spots);
        assert_eq!((s.sun_distance, s.cascade_blend), (20.0, 0.5));
        v.strength = f32::NAN;
        assert!(shadow_settings_in(Some(v), None).is_err());
        v.strength = 1.0;
        v.cascades = 5;
        assert!(shadow_settings_in(Some(v), None).is_err());
    }
}

fn environment_options_in(o: Option<EnvironmentOptions>) -> g::EnvironmentOptions {
    let d = g::EnvironmentOptions::default();
    let Some(o) = o else { return d };
    let pick = |v: u32, default: u32| if v == 0 { default } else { v };
    g::EnvironmentOptions {
        cube_size: pick(o.cube_size, d.cube_size),
        irradiance_size: pick(o.irradiance_size, d.irradiance_size),
        irradiance_source_size: pick(o.irradiance_source_size, d.irradiance_source_size),
        prefiltered_size: pick(o.prefiltered_size, d.prefiltered_size),
        prefiltered_mip_levels: pick(o.prefiltered_mip_levels, d.prefiltered_mip_levels),
        specular_sample_count: pick(o.specular_sample_count, d.specular_sample_count),
        max_source_width: pick(o.max_source_width, d.max_source_width),
    }
}

/// #70. An ENVIRONMENT from an equirectangular panorama of linear RGBA32F pixels (rows top
/// first): baked on the GPU when the command is applied (radiance cube, irradiance, prefiltered
/// reflections; about 40 ms of queued GPU work for 1024 x 512 at the default sizes, so a frame
/// may be missed then: make environments at the start). Use it as the image-based light (#67),
/// a skybox (#72) or the water's reflection (#95). The pixels are copied.
///
/// # Safety
///
/// `s` live; `rgba32f` has `width * height * 4` floats; `o` null or with its `size`; `out`
/// writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_environment_create(s: *mut CbhmdSession, width: u32, height: u32, rgba32f: *const f32, o: *const EnvironmentOptions, out: *mut u64) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        if width == 0 || height == 0 || width > MAX_TEXTURE_SIDE || height > MAX_TEXTURE_SIDE {
            return Err(Fail::arg(format!("a panorama of {width} x {height}: each side must be 1..={MAX_TEXTURE_SIDE}")));
        }
        // SAFETY: as above.
        let pixels = unsafe { records(rgba32f, width * height * 4, "rgba32f") }?;
        let image = g::FloatImage::from_rgba(pixels, width, height).map_err(|e| Fail::arg(e.to_string()))?;
        // SAFETY: as above.
        let options = environment_options_in(if o.is_null() { None } else { Some(unsafe { read_in(o, "o") }?) });
        let image = Arc::new(image);
        let h = create_effect(session, HandleKind::Environment, |handle| EffectCommand::EnvironmentCreate { handle, image, options })?;
        out_handle(out, h)?;
        Ok(status::OK)
    })
}

/// #71. An environment baked from the analytic sky (a zenith-to-horizon gradient, a ground
/// colour, a haze band and glow around the sun, an optional sun disc; linear colours).
///
/// # Safety
///
/// `s` live; `p` with its `size`; `o` null or with its `size`; `out` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_environment_create_procedural(s: *mut CbhmdSession, p: *const ProceduralSky, o: *const EnvironmentOptions, out: *mut u64) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        // SAFETY: as above.
        let p = unsafe { read_in(p, "p") }?;
        finite(&[p.sun_direction.x, p.sun_direction.y, p.sun_direction.z, p.sun_intensity, p.sun_angular_radius, p.sun_glow, p.turbidity, p.intensity, p.up.x, p.up.y, p.up.z], "the procedural sky")?;
        let sky = g::ProceduralSkyOptions {
            sun_direction: v3(p.sun_direction),
            sun_color: color4(p.sun_color),
            sun_intensity: p.sun_intensity,
            sun_angular_radius: p.sun_angular_radius,
            sun_glow: p.sun_glow,
            zenith_color: color4(p.zenith),
            horizon_color: color4(p.horizon),
            ground_color: color4(p.ground),
            turbidity: p.turbidity,
            intensity: p.intensity,
            up: v3(p.up),
        };
        // SAFETY: as above.
        let options = environment_options_in(if o.is_null() { None } else { Some(unsafe { read_in(o, "o") }?) });
        let h = create_effect(session, HandleKind::Environment, |handle| EffectCommand::EnvironmentProcedural { handle, sky, options })?;
        out_handle(out, h)?;
        Ok(status::OK)
    })
}

/// #71a. The sizes an environment was baked at; `NOT_FOUND` until the command that makes it
/// was applied (the next frame).
///
/// # Safety
///
/// `s` live; `out` with its `size`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_environment_info(s: *mut CbhmdSession, environment: u64, out: *mut EnvironmentInfo) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        let info = session.environment_info(handle(environment))?.ok_or_else(|| Fail::new(status::NOT_FOUND, "the environment is not baked yet (it is made in the next frame)"))?;
        let o = EnvironmentInfo { size: 24, cube_size: info.size, irradiance_size: info.irradiance_size, prefiltered_size: info.prefiltered_size, prefiltered_mip_levels: info.prefiltered_mip_levels, procedural: u8::from(info.is_procedural), pad: [0; 3] };
        // SAFETY: as above.
        unsafe { write_out(out, &o, "out") }?;
        Ok(status::OK)
    })
}

/// #78. Bloom (bright parts glow): a bright pass with a soft knee above `threshold`, a chain of
/// `radius` (1..8) blurred levels added back at `intensity`. It puts the scene on the HDR path
/// (#77). COST on the development GPU: about 3.8 ms for both eyes at full resolution (+0.8 ms of
/// the HDR path); off costs nothing.
///
/// # Safety
///
/// `s` live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_bloom_set(s: *mut CbhmdSession, enabled: u8, threshold: f32, soft_knee: f32, intensity: f32, radius: i32) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        let bloom = if enabled != 0 {
            finite(&[threshold, soft_knee, intensity], "the bloom")?;
            Some(g::BloomSettings { threshold: threshold.max(0.0), soft_knee: soft_knee.clamp(0.0, 1.0), intensity: intensity.max(0.0), radius: radius.clamp(1, 8) as u32 })
        } else {
            None
        };
        effect(session, EffectCommand::Bloom(bloom))?;
        Ok(status::OK)
    })
}

/// #95. The environment the water reflects where its screen-space reflections find nothing (0:
/// the sky's colours).
///
/// # Safety
///
/// `s` live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_water_reflection_environment_set(s: *mut CbhmdSession, environment: u64) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        let env = optional(environment, HandleKind::Environment, session)?;
        effect(session, EffectCommand::WaterReflection(env))?;
        Ok(status::OK)
    })
}

// ---------------------------------------------------------------------------------------
// Glow layers and particle systems (#81-87)
// ---------------------------------------------------------------------------------------

fn glow_options(blend: u32, has_near_fade: u8, near_start: f32, near_end: f32, visible: bool) -> Result<g::GlowLayerOptions, Fail> {
    finite(&[near_start, near_end], "the near fade")?;
    Ok(g::GlowLayerOptions { near_fade: (has_near_fade != 0).then_some(g::GlowNearFade { start: near_start, end: near_end }), blend: blend_in(blend)?, visible })
}

/// #81. A glow layer (additive or transparent; with a near fade, glows closer to an eye than
/// `near_end` fade out by `near_start`): empty and visible. `capacity` is the managed side's
/// limit (not a native one). Its glows are drawn in both eyes after the blended parts, facing
/// each eye, pulsing with the session's clock. COST: 43 glows about 0.3 ms on the development
/// GPU; nothing until the first layer.
///
/// # Safety
///
/// `s` live; `out` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_glow_layer_create(s: *mut CbhmdSession, capacity: u32, blend: u32, has_near_fade: u8, near_start: f32, near_end: f32, out: *mut u64) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        let _ = capacity;
        let options = glow_options(blend, has_near_fade, near_start, near_end, true)?;
        let h = create_effect(session, HandleKind::GlowLayer, |handle| EffectCommand::GlowCreate { handle, options })?;
        out_handle(out, h)?;
        Ok(status::OK)
    })
}

/// #81a. A glow layer's blend, near fade and visibility.
///
/// # Safety
///
/// `s` live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_glow_layer_options_set(s: *mut CbhmdSession, layer: u64, blend: u32, has_near_fade: u8, near_start: f32, near_end: f32, visible: u8) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        session.check(handle(layer), HandleKind::GlowLayer)?;
        let options = glow_options(blend, has_near_fade, near_start, near_end, visible != 0)?;
        effect(session, EffectCommand::GlowOptions { handle: handle(layer), options })?;
        Ok(status::OK)
    })
}

/// #82. A glow layer's glows (replaces the list; drawn every frame until replaced).
///
/// # Safety
///
/// `s` live; `glows` has `count` records (or is null with 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_glow_layer_set(s: *mut CbhmdSession, layer: u64, glows: *const Glow, count: u32) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        session.check(handle(layer), HandleKind::GlowLayer)?;
        // SAFETY: as above.
        let list = unsafe { records(glows, count, "glows") }?;
        let mut out = Vec::with_capacity(list.len());
        for (i, w) in list.iter().enumerate() {
            finite(&[w.position.x, w.position.y, w.position.z, w.size, w.color.x, w.color.y, w.color.z, w.intensity, w.pulse_rate, w.pulse_depth, w.pulse_phase, w.right.x, w.right.y, w.right.z, w.up.x, w.up.y, w.up.z], &format!("glow {i}"))?;
            let glow = g::Glow { position: v3(w.position), size: w.size, color: v3(w.color), intensity: w.intensity, pulse: (w.has_pulse != 0).then_some(g::GlowPulse { rate: w.pulse_rate, depth: w.pulse_depth, phase: w.pulse_phase }) };
            let facing = match w.facing {
                0 => g::GlowFacing::Camera,
                1 => g::GlowFacing::Fixed { right: v3(w.right), up: v3(w.up) },
                f => return Err(Fail::arg(format!("glow {i}'s facing {f} must be 0 (each eye) or 1 (fixed)"))),
            };
            out.push((glow, facing));
        }
        effect(session, EffectCommand::GlowSet { handle: handle(layer), glows: out })?;
        Ok(status::OK)
    })
}

/// #83. A GPU particle system (`capacity` particles at most, `seed`, blend 0 additive or 1
/// transparent, `max_step` seconds the largest step a frame takes): simulated ONCE per frame
/// by a compute pass, drawn in each eye; configure it with #84. COST: four systems of 5632
/// particles about 0.5 ms on the development GPU (compute included).
///
/// # Safety
///
/// `s` live; `o` with its `size`; `out` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_particles_create(s: *mut CbhmdSession, o: *const ParticleOptions, out: *mut u64) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        // SAFETY: as above.
        let o = unsafe { read_in(o, "o") }?;
        if o.capacity == 0 || o.capacity > g::MAX_PARTICLE_CAPACITY {
            return Err(Fail::arg(format!("capacity {} must be 1..={}", o.capacity, g::MAX_PARTICLE_CAPACITY)));
        }
        let options = g::ParticleSystemOptions { capacity: o.capacity, seed: o.seed, blend: blend_in(o.blend)?, max_step: if o.max_step > 0.0 && o.max_step.is_finite() { o.max_step } else { 0.1 }, label: None };
        let h = create_effect(session, HandleKind::ParticleSystem, |handle| EffectCommand::ParticlesCreate { handle, options })?;
        out_handle(out, h)?;
        Ok(status::OK)
    })
}

/// #84. A particle system's settings (forces and the look over life, streaks, lit, visible, a
/// texture or 0 for the round dot) and its WHOLE emitter list (at least one, at most 256; the
/// existing ones change in place).
///
/// # Safety
///
/// `s` live; `st` with its `size`; `emitters` has `count` records.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_particles_configure(s: *mut CbhmdSession, ps: u64, st: *const ParticleSettings, emitters: *const ParticleEmitter, count: u32) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        session.check(handle(ps), HandleKind::ParticleSystem)?;
        // SAFETY: as above.
        let st = unsafe { read_in(st, "st") }?;
        // SAFETY: as above.
        let list = unsafe { records(emitters, count, "emitters") }?;
        if list.is_empty() || list.len() > g::MAX_PARTICLE_EMITTERS {
            return Err(Fail::arg(format!("{} emitters: 1 to {}", list.len(), g::MAX_PARTICLE_EMITTERS)));
        }
        finite(&[st.acceleration.x, st.acceleration.y, st.acceleration.z, st.drag, st.size_birth, st.size_death, st.opacity_birth, st.opacity_death, st.intensity, st.fade_out, st.stretch_factor, st.stretch_max], "the particle settings")?;
        let settings = g::ParticleSettings {
            acceleration: v3(st.acceleration),
            drag: st.drag,
            size_at_birth: st.size_birth,
            size_at_death: st.size_death,
            color_at_birth: v3(st.color_birth),
            color_at_death: v3(st.color_death),
            opacity_at_birth: st.opacity_birth,
            opacity_at_death: st.opacity_death,
            intensity: st.intensity,
            fade_out: st.fade_out,
        };
        let mut out = Vec::with_capacity(list.len());
        for (i, e) in list.iter().enumerate() {
            finite(&[e.radius, e.half_extents.x, e.half_extents.y, e.half_extents.z, e.angle, e.position.x, e.position.y, e.position.z, e.direction.x, e.direction.y, e.direction.z, e.spread, e.rate, e.speed_min, e.speed_max, e.life_min, e.life_max], &format!("emitter {i}"))?;
            let shape = match e.shape {
                0 => g::EmitterShape::Point,
                1 => g::EmitterShape::Sphere { radius: e.radius },
                2 => g::EmitterShape::Box { half_extents: v3(e.half_extents) },
                3 => g::EmitterShape::Cone { radius: e.radius, angle: e.angle },
                k => return Err(Fail::arg(format!("emitter {i}'s shape {k} must be 0 to 3"))),
            };
            out.push(g::ParticleEmitter { shape, position: v3(e.position), direction: v3(e.direction), spread: e.spread, rate: e.rate, speed_min: e.speed_min, speed_max: e.speed_max, lifetime_min: e.life_min, lifetime_max: e.life_max });
        }
        let texture = optional(st.texture, HandleKind::Texture, session)?;
        let config = ParticleConfig { settings, stretch: (st.has_stretch != 0).then_some(g::ParticleStretch { factor: st.stretch_factor, max: st.stretch_max }), lit: st.lit != 0, visible: st.visible != 0, texture, emitters: out };
        effect(session, EffectCommand::ParticlesConfigure { handle: handle(ps), config: Box::new(config) })?;
        Ok(status::OK)
    })
}

/// #85. `count` particles spawned at once from emitter `emitter` (-1: the first).
///
/// # Safety
///
/// `s` live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_particles_burst(s: *mut CbhmdSession, ps: u64, emitter: i32, count: u32) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        session.check(handle(ps), HandleKind::ParticleSystem)?;
        effect(session, EffectCommand::ParticlesBurst { handle: handle(ps), emitter: emitter.max(0) as usize, count })?;
        Ok(status::OK)
    })
}

/// #86. Every particle of a system removed; its clock starts again.
///
/// # Safety
///
/// `s` live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_particles_reset(s: *mut CbhmdSession, ps: u64) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        session.check(handle(ps), HandleKind::ParticleSystem)?;
        effect(session, EffectCommand::ParticlesReset(handle(ps)))?;
        Ok(status::OK)
    })
}

/// #87. What a particle system or a wave field did as of the last frame; `NOT_FOUND` before its
/// first frame.
///
/// # Safety
///
/// `s` live; `out` writable; `frame` writable or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_effect_state_read(s: *mut CbhmdSession, h: u64, out: *mut EffectState, frame: *mut u64) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        let (f, state) = session.effect_state(handle(h))?;
        let st = state.ok_or_else(|| Fail::new(status::NOT_FOUND, "no frame has run it yet"))?;
        let o = EffectState { simulated_time: st.simulated_time, steps_taken: st.steps_taken, spawned: st.spawned, alive_at_most: st.alive_at_most, last_step_count: st.last_step_count, pad: 0 };
        // SAFETY: as above.
        unsafe { write_fixed(out, o, "out") }?;
        if !frame.is_null() {
            // SAFETY: as above.
            unsafe { frame.write(f) };
        }
        Ok(status::OK)
    })
}

// ---------------------------------------------------------------------------------------
// Water (#88-94)
// ---------------------------------------------------------------------------------------

fn edge_in(kind: u32, width: u32) -> Result<g::WaveEdge, Fail> {
    match kind {
        0 => Ok(g::WaveEdge::Reflect),
        1 => Ok(g::WaveEdge::Absorb { width: width.max(1) }),
        2 => Ok(g::WaveEdge::Wrap),
        k => Err(Fail::arg(format!("edge kind {k} must be 0 (reflect), 1 (absorb) or 2 (wrap)"))),
    }
}

/// #88. A WAVE FIELD: water simulated on the GPU on a grid of `columns` x `rows` cells over
/// `extent` field units, stepped by the session's clock in the frame's work before the eyes.
///
/// # Safety
///
/// `s` live; `o` with its `size`; `out` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_wave_field_create(s: *mut CbhmdSession, o: *const WaveFieldOptions, out: *mut u64) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        // SAFETY: as above.
        let o = unsafe { read_in(o, "o") }?;
        finite(&[o.extent.x, o.extent.y, o.wave_speed, o.damping, o.steps_per_second], "the wave field options")?;
        let options = g::WaveFieldOptions {
            columns: o.columns,
            rows: o.rows,
            size: v2(o.extent),
            wave_speed: o.wave_speed,
            damping: o.damping,
            edge: edge_in(o.edge_kind, o.edge_width)?,
            steps_per_second: o.steps_per_second,
            max_steps_per_frame: o.max_steps_per_frame,
            label: None,
        };
        let h = create_effect(session, HandleKind::WaveField, |handle| EffectCommand::WaveFieldCreate { handle, options })?;
        out_handle(out, h)?;
        Ok(status::OK)
    })
}

/// #89. A wave field's wave speed (`what` bit 1), damping (2), edge (4) and solid mask (8:
/// `mask_cells` of `mask_columns` x `mask_rows`, 0 water to 1 solid, rows first; null removes
/// the mask). A mask's sides must each lie in the wave fields' grid range
/// ([`g::WAVE_GRID_RANGE`], 8 to 2048 cells: a mask has the grid of its field), else
/// INVALID_ARGUMENT before any cell is read. (Without that check a size whose cell count does
/// not fit 32 bits wrapped, a short slice was read and the copy panicked - reported as INTERNAL
/// - and a huge valid size was allocated and copied without limit.)
///
/// # Safety
///
/// `s` live; `mask_cells` null or `mask_columns * mask_rows` floats.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_wave_field_configure(s: *mut CbhmdSession, f: u64, what: u32, wave_speed: f32, damping: f32, edge_kind: u32, edge_width: u32, mask_cells: *const f32, mask_columns: u32, mask_rows: u32) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        session.check(handle(f), HandleKind::WaveField)?;
        finite(&[wave_speed, damping], "the wave field")?;
        let mask = if what & 8 != 0 {
            if mask_cells.is_null() {
                Some(None)
            } else {
                let (low, high) = g::WAVE_GRID_RANGE;
                if !(low..=high).contains(&mask_columns) || !(low..=high).contains(&mask_rows) {
                    return Err(Fail::arg(format!("a wave mask of {mask_columns} x {mask_rows} cells: each side {low}..={high} (the field's grid)")));
                }
                // At most 2048 x 2048 after the check above, so the count fits.
                let count = mask_columns.checked_mul(mask_rows).ok_or_else(|| Fail::arg("the wave mask's cell count does not fit 32 bits".to_string()))?;
                // SAFETY: as above.
                let cells = unsafe { records(mask_cells, count, "mask_cells") }?;
                let mut m = g::WaveMask::new(mask_columns, mask_rows);
                for row in 0..mask_rows {
                    for column in 0..mask_columns {
                        m.set(column, row, cells[(row * mask_columns + column) as usize]);
                    }
                }
                Some(Some(m))
            }
        } else {
            None
        };
        effect(
            session,
            EffectCommand::WaveFieldConfigure {
                handle: handle(f),
                speed: (what & 1 != 0).then_some(wave_speed),
                damping: (what & 2 != 0).then_some(damping),
                edge: if what & 4 != 0 { Some(edge_in(edge_kind, edge_width)?) } else { None },
                mask,
            },
        )?;
        Ok(status::OK)
    })
}

/// #90. A disturbance of a wave field: a drop, a wake in a slot (set or cleared), rain (set or
/// cleared), or a pointer stirring it (press, move, release: a drop where it presses and a
/// wake that follows it; `has_point` 0 means the pointer is off the field).
///
/// # Safety
///
/// `s` live; `d` with its `size`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_wave_field_disturb(s: *mut CbhmdSession, f: u64, d: *const WaveDisturb) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        session.check(handle(f), HandleKind::WaveField)?;
        // SAFETY: as above.
        let d = unsafe { read_in(d, "d") }?;
        finite(&[d.position.x, d.position.y, d.radius, d.depth, d.strength, d.bob, d.bob_rate, d.wake_radius, d.rain_rate, d.radius_min, d.radius_max, d.depth_min, d.depth_max, d.area_min.x, d.area_min.y, d.area_max.x, d.area_max.y], "the disturbance")?;
        let drop = g::WaveDrop { position: v2(d.position), radius: d.radius, depth: d.depth };
        let wake = g::WaveWake { position: v2(d.position), radius: d.wake_radius, strength: d.strength, bob: d.bob, bob_rate: d.bob_rate };
        let point = (d.has_point != 0).then(|| v2(d.position));
        let stir = g::WaveStir { drop, wake };
        let disturbance = match d.op {
            0 => WaveDisturbance::Drop(drop),
            1 => WaveDisturbance::Wake(d.slot_or_pointer as usize, Some(wake)),
            2 => WaveDisturbance::Wake(d.slot_or_pointer as usize, None),
            3 => WaveDisturbance::Rain(Some(g::WaveRain { rate: d.rain_rate, radius: (d.radius_min, d.radius_max), depth: (d.depth_min, d.depth_max), area: (d.has_area != 0).then(|| (v2(d.area_min), v2(d.area_max))), seed: d.seed })),
            4 => WaveDisturbance::Rain(None),
            5 => WaveDisturbance::StirPress(d.slot_or_pointer, point, stir),
            6 => WaveDisturbance::StirMove(d.slot_or_pointer, point, stir),
            7 => WaveDisturbance::StirRelease(d.slot_or_pointer),
            op => return Err(Fail::arg(format!("disturbance {op} must be 0 to 7"))),
        };
        effect(session, EffectCommand::WaveFieldDisturb { handle: handle(f), disturbance })?;
        Ok(status::OK)
    })
}

/// #91. A wave field back to still water.
///
/// # Safety
///
/// `s` live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_wave_field_reset(s: *mut CbhmdSession, f: u64) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        session.check(handle(f), HandleKind::WaveField)?;
        effect(session, EffectCommand::WaveFieldReset(handle(f)))?;
        Ok(status::OK)
    })
}

fn water_spec_in(session: &Session, w: &WaterSurface, waves: &[Gerstner]) -> Result<WaterSurfaceSpec, Fail> {
    finite(
        &[w.center.x, w.center.y, w.center.z, w.extent.x, w.extent.y, w.rotation, w.field_extent.x, w.field_extent.y, w.height_scale, w.gravity, w.detail_strength, w.detail_wavelength, w.detail_speed, w.turbidity, w.refraction, w.reflectivity, w.roughness, w.sun_glint, w.soft_shore, w.mask_threshold, w.flow.x, w.flow.y],
        "the water surface",
    )?;
    let field = if w.field != 0 {
        let h = handle(w.field);
        if !(session.check(h, HandleKind::WaveField).is_ok() || session.check(h, HandleKind::Texture).is_ok()) {
            return Err(Fail::new(status::INVALID_HANDLE, format!("field {:#x} is not a live wave field or texture", w.field)));
        }
        Some((h, v2(w.field_extent), w.height_scale, w.displace != 0))
    } else {
        None
    };
    let mask = if w.mask != 0 {
        let h = handle(w.mask);
        if !(session.check(h, HandleKind::WaterMask).is_ok() || session.check(h, HandleKind::Texture).is_ok()) {
            return Err(Fail::new(status::INVALID_HANDLE, format!("mask {:#x} is not a live water mask or texture", w.mask)));
        }
        Some((h, w.mask_threshold))
    } else {
        None
    };
    let open_waves = if w.has_waves != 0 {
        let list: Vec<g::GerstnerWave> = waves.iter().map(|g| g::GerstnerWave { direction: g.direction, wavelength: g.wavelength, amplitude: g.amplitude, steepness: g.steepness, phase: g.phase, speed: (!g.speed.is_nan()).then_some(g.speed) }).collect();
        let sea = g::OpenWaterWaves::new(list).map_err(|e| Fail::arg(e.to_string()))?;
        Some(if w.gravity > 0.0 { sea.with_gravity(w.gravity) } else { sea })
    } else {
        None
    };
    let look = g::WaterLook {
        absorption: v3(w.absorption),
        scattering_color: v3(w.scattering_color),
        turbidity: w.turbidity,
        refraction: w.refraction,
        reflectivity: w.reflectivity,
        roughness: w.roughness,
        sun_glint: w.sun_glint,
        caustics: (w.has_caustics != 0).then_some(g::WaterCaustics { strength: w.caustics_strength, scale: w.caustics_scale, speed: w.caustics_speed, focus: w.caustics_focus, depth_fade: w.caustics_depth_fade }),
        screen_reflections: w.screen_reflections != 0,
        local_light_highlights: w.local_light_highlights != 0,
        receives_shadows: w.receives_shadows != 0,
        soft_shore: w.soft_shore,
        sheen: g::WaterSheen { strength: w.sheen_strength, scale: w.sheen_scale, drift: w.sheen_drift, slope_gain: w.sheen_slope_gain, height_gain: w.sheen_height_gain },
    };
    let surface = g::WaterSurface {
        center: v3(w.center),
        size: v2(w.extent),
        rotation: w.rotation,
        grid: w.grid.clamp(1, g::WaterSurface::MAX_GRID),
        field: None,
        open_waves,
        detail: g::WaterDetail { strength: w.detail_strength, wavelength: w.detail_wavelength, speed: w.detail_speed, seed: w.detail_seed },
        look,
        mask: None,
        flow: v2(w.flow),
    };
    Ok(WaterSurfaceSpec { surface, field, mask })
}

/// #92. A WATER SURFACE: a rectangle of water (`extent` metres about `center`, turned by
/// `rotation` about +Y, `grid` vertices a side) over a wave field or a height texture, with
/// open-water (Gerstner) waves, a detail ripple, the look (absorption, scattering, refraction,
/// reflection, sun glints, caustics, sheen), a coverage mask and a flow. While a surface is
/// visible every eye is drawn in TWO passes with a capture of the eye's picture between them,
/// and the frame never uses multiview. COST on the development GPU (a large pond, both eyes at
/// full resolution): the look at its default values about +20.6 ms - screen-space reflections about
/// 13 ms and caustics about 2 ms of it - which is far too dear for 90 Hz there; without both
/// about +5.4 ms (+3.4 ms at render scale 0.75). Turn `screen_reflections` off (and possibly
/// caustics) on this class of GPU.
///
/// # Safety
///
/// `s` live; `w` with its `size`; `waves` has `wave_count` records; `out` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_water_surface_create(s: *mut CbhmdSession, w: *const WaterSurface, waves: *const Gerstner, wave_count: u32, out: *mut u64) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        // SAFETY: as above.
        let w = unsafe { read_in(w, "w") }?;
        // SAFETY: as above.
        let list = unsafe { records(waves, wave_count, "waves") }?;
        let spec = water_spec_in(session, &w, list)?;
        let h = create_effect(session, HandleKind::WaterSurface, |handle| EffectCommand::WaterSurface { handle, spec: Box::new(spec) })?;
        out_handle(out, h)?;
        Ok(status::OK)
    })
}

/// #93. A water surface's new description (as #92).
///
/// # Safety
///
/// `s` live; `w` with its `size`; `waves` has `wave_count` records.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_water_surface_update(s: *mut CbhmdSession, surface: u64, w: *const WaterSurface, waves: *const Gerstner, wave_count: u32) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        session.check(handle(surface), HandleKind::WaterSurface)?;
        // SAFETY: as above.
        let w = unsafe { read_in(w, "w") }?;
        // SAFETY: as above.
        let list = unsafe { records(waves, wave_count, "waves") }?;
        let spec = water_spec_in(session, &w, list)?;
        effect(session, EffectCommand::WaterSurface { handle: handle(surface), spec: Box::new(spec) })?;
        Ok(status::OK)
    })
}

/// #94. A water MASK from coverage cells (0..255, `columns` x `rows`, rows first): where it is
/// at or below a surface's threshold no water is drawn. `threshold` is recorded for the managed
/// side (a surface carries its own).
///
/// # Safety
///
/// `s` live; `coverage` has `columns * rows` bytes; `out` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_water_mask_create(s: *mut CbhmdSession, coverage: *const u8, columns: u32, rows: u32, threshold: f32, out: *mut u64) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        let _ = threshold;
        if columns == 0 || rows == 0 || columns > g::WaterCoverage::MAX_CELLS || rows > g::WaterCoverage::MAX_CELLS {
            return Err(Fail::arg(format!("a mask of {columns} x {rows} cells: each side 1..={}", g::WaterCoverage::MAX_CELLS)));
        }
        // SAFETY: as above.
        let cells = unsafe { bytes_in(coverage, u64::from(columns) * u64::from(rows), "coverage") }?;
        let mut c = g::WaterCoverage::new(columns, rows);
        for row in 0..rows {
            for column in 0..columns {
                c.set(column, row, f32::from(cells[(row * columns + column) as usize]) / 255.0);
            }
        }
        let coverage = Arc::new(c);
        let h = create_effect(session, HandleKind::WaterMask, |handle| EffectCommand::WaterMaskCreate { handle, coverage })?;
        out_handle(out, h)?;
        Ok(status::OK)
    })
}

// ---------------------------------------------------------------------------------------
// Panels showing sprite lists and textures (#101, #102); ray casts (#104)
// ---------------------------------------------------------------------------------------

/// #101. A panel's content: a SPRITE LIST drawn into a `width` x `height` canvas (C#'s
/// SpriteBatch), on the GPU, once when the list changes or an animated texture in it shows a
/// new frame - never per eye. The canvas is transparent where nothing is drawn and shown with
/// premultiplied alpha. `blend`: BlendPreset's number (0 opaque, 1 alpha blend, 2 premultiplied
/// alpha, 3 additive, 4 multiply, 5 premultiplied additive, 6 premultiplied multiply); `flags`
/// 1: nearest-texel filtering. Text sprites name a font (not the dot font) and take their text
/// from `text_pool`. COST: a 640 x 400 canvas redrawn every frame about 0.1 ms on the
/// development GPU.
///
/// # Safety
///
/// `s` live; `sprites` has `count` records; `text_pool` has `pool_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_panel_sprites_set(s: *mut CbhmdSession, panel: u64, width: u32, height: u32, blend: u32, sprites: *const Sprite, count: u32, text_pool: *const u8, pool_len: u32, flags: u32) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        session.check(handle(panel), HandleKind::Panel)?;
        if !(1..=MAX_TEXTURE_SIDE).contains(&width) || !(1..=MAX_TEXTURE_SIDE).contains(&height) {
            return Err(Fail::arg(format!("a canvas of {width} x {height}: each side must be 1..={MAX_TEXTURE_SIDE}")));
        }
        if blend > 6 {
            return Err(Fail::arg(format!("blend {blend} must be 0 to 6")));
        }
        // SAFETY: as above.
        let list = unsafe { records(sprites, count, "sprites") }?;
        // SAFETY: as above.
        let pool = unsafe { bytes_in(text_pool, u64::from(pool_len), "text_pool") }?;
        let mut items = Vec::with_capacity(list.len());
        for (i, sp) in list.iter().enumerate() {
            let mut numbers: Vec<f32> = sp.dest.iter().chain(&sp.source).chain(&sp.color).copied().collect();
            numbers.extend(sp.points.iter().flat_map(|p| [p.x, p.y]));
            numbers.extend_from_slice(&sp.transform.m);
            numbers.extend_from_slice(&[sp.thickness, sp.text_size]);
            finite(&numbers, &format!("sprite {i}"))?;
            if sp.kind > 9 {
                return Err(Fail::arg(format!("sprite {i}'s kind {} must be 0 to 9", sp.kind)));
            }
            let texture = if sp.kind <= 1 { Some(optional(sp.texture, HandleKind::Texture, session)?.ok_or_else(|| Fail::arg(format!("sprite {i} draws a texture but names none")))?) } else { None };
            let (font, text) = if sp.kind == 9 {
                let end = sp.text_offset as usize + sp.text_len as usize;
                let bytes = pool.get(sp.text_offset as usize..end).ok_or_else(|| Fail::arg(format!("sprite {i}'s text lies outside the pool")))?;
                let text = std::str::from_utf8(bytes).map_err(|_| Fail::arg(format!("sprite {i}'s text is not UTF-8")))?;
                crate::scene_api::outline_font_check(sp.font)?;
                (Some(handle(sp.font)), text.to_string())
            } else {
                (None, String::new())
            };
            items.push(SpriteItem {
                kind: sp.kind,
                texture,
                dest: sp.dest,
                source: sp.source,
                points: sp.points.map(|p| GVec2::new(p.x, p.y)),
                color: sp.color,
                thickness: sp.thickness,
                segments: sp.segments,
                transform: sp.transform.m,
                font,
                text_size: sp.text_size,
                text,
            });
        }
        let spec = SpriteSpec { width, height, blend, nearest: flags & 1 != 0, items };
        session.command(Command::PanelSprites { handle: handle(panel), list: Box::new(spec) })?;
        Ok(status::OK)
    })
}

/// #102. A panel's content: a TEXTURE (an ordinary, animated or text texture; straight alpha),
/// shown as it is and as it changes; hits report pixels of its size.
///
/// # Safety
///
/// `s` live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_panel_texture_set(s: *mut CbhmdSession, panel: u64, texture: u64) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        session.check(handle(panel), HandleKind::Panel)?;
        session.check(handle(texture), HandleKind::Texture)?;
        session.command(Command::PanelTexture { handle: handle(panel), texture: handle(texture) })?;
        Ok(status::OK)
    })
}

/// #104. The nearest thing a ray from `origin` along `direction` hits: panels (`targets` bit 1,
/// by their rectangles, with the pixel) and instances (bit 2: model instances, mesh instances
/// and levels of detail - reported as their first level's instance - by their world culling
/// BOUNDS, not their triangles), as the last frame drew them; `kind` 0 when nothing is hit.
/// Synchronous: it never waits for the frame loop. The FIRST call of a session switches the
/// publication of what rays can hit on (it costs the frame loop a few microseconds a frame from
/// then on), so it answers from the next frame.
///
/// # Safety
///
/// `s` live; `out` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cbhmd_ray_cast(s: *mut CbhmdSession, origin: Vec3, direction: Vec3, targets: u32, out: *mut RayHit) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract.
        let session = unsafe { session(s) }?;
        finite(&[origin.x, origin.y, origin.z, direction.x, direction.y, direction.z], "the ray")?;
        let hit = session.ray_cast(GVec3::new(origin.x, origin.y, origin.z), GVec3::new(direction.x, direction.y, direction.z), targets);
        let o = match hit {
            Some(h) => RayHit { kind: h.kind, pad: 0, handle: h.handle.0, pixel: Vec2 { x: h.pixel.x, y: h.pixel.y }, point: Vec3 { x: h.point.x, y: h.point.y, z: h.point.z }, distance: h.distance },
            None => RayHit::default(),
        };
        // SAFETY: as above.
        unsafe { write_fixed(out, o, "out") }?;
        Ok(status::OK)
    })
}
