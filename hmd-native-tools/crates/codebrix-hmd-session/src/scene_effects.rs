//! The scene commands of the effects (ABI 1.2): animated textures, local lights, shadows,
//! environments, bloom, glow layers, particle systems and water, applied to the session's
//! `codebrix_hmd_graphics::Scene` (a child module of [`crate::scene`], so that it shares the
//! bridge's maps). Every one costs nothing until used: the scene makes nothing for a feature
//! nobody asked for.

use std::collections::HashMap;
use std::sync::Arc;

use codebrix_hmd_graphics as g;
use codebrix_hmd_graphics::glam::{Vec2, Vec3};

use super::SceneBridge;
use crate::handles::Handle;
use crate::session::Shared;

/// A wave field's disturbance (the C interface's `CbhmdWaveDisturb`).
#[derive(Debug, Clone, PartialEq)]
pub enum WaveDisturbance {
    /// A drop.
    Drop(g::WaveDrop),
    /// A wake in a slot (None clears it).
    Wake(usize, Option<g::WaveWake>),
    /// Rain (None stops it).
    Rain(Option<g::WaveRain>),
    /// A pointer stirring: pressed, moved (at a point of the field, or off it), released.
    StirPress(u32, Option<Vec2>, g::WaveStir),
    /// The stirring pointer moved.
    StirMove(u32, Option<Vec2>, g::WaveStir),
    /// The stirring pointer was released.
    StirRelease(u32),
}

/// A water surface as the application describes it (the field, the mask and the waves named
/// by session handles).
#[derive(Debug, Clone, PartialEq)]
pub struct WaterSurfaceSpec {
    /// The surface; its `field` and `mask` are filled from the handles below when applied.
    pub surface: g::WaterSurface,
    /// The field under it (a wave field or a texture) with its size, height scale and whether
    /// it displaces the vertices.
    pub field: Option<(Handle, Vec2, f32, bool)>,
    /// The coverage mask and its threshold.
    pub mask: Option<(Handle, f32)>,
}

/// A particle system's whole configuration (the C interface's `cbhmd_particles_configure`).
#[derive(Debug, Clone, PartialEq)]
pub struct ParticleConfig {
    /// Forces and the look over life.
    pub settings: g::ParticleSettings,
    /// Streaks along the motion.
    pub stretch: Option<g::ParticleStretch>,
    /// Lit by the scene's light.
    pub lit: bool,
    /// Drawn.
    pub visible: bool,
    /// The texture (None: the round dot).
    pub texture: Option<Handle>,
    /// Every emitter, the first first.
    pub emitters: Vec<g::ParticleEmitter>,
}

/// An effects command (one variant of [`super::SceneCommand::Effect`]).
#[derive(Debug, Clone, PartialEq)]
pub enum EffectCommand {
    /// An animated texture (a texture handle) from equally sized RGBA8 frames.
    AnimatedTextureCreate {
        /// Its handle.
        handle: Handle,
        /// Frame size.
        width: u32,
        /// Frame height.
        height: u32,
        /// The frames back to back, tightly packed.
        frames: Arc<[u8]>,
        /// How it shows them.
        options: Box<g::AnimatedTextureOptions>,
    },
    /// An animated texture's loop mode (and a restart from its first frame).
    AnimatedTextureLoop {
        /// The texture.
        handle: Handle,
        /// The loop mode.
        loop_mode: g::AnimationLoopMode,
        /// Start again.
        restart: bool,
    },
    /// The local lights (replaces the list).
    LocalLights(Vec<g::LocalLight>),
    /// The shadows.
    Shadows(g::ShadowSettings),
    /// An environment from a linear panorama.
    EnvironmentCreate {
        /// Its handle.
        handle: Handle,
        /// The panorama.
        image: Arc<g::FloatImage>,
        /// Bake sizes.
        options: g::EnvironmentOptions,
    },
    /// An environment from the analytic sky.
    EnvironmentProcedural {
        /// Its handle.
        handle: Handle,
        /// The sky.
        sky: g::ProceduralSkyOptions,
        /// Bake sizes.
        options: g::EnvironmentOptions,
    },
    /// Bloom (None: off).
    Bloom(Option<g::BloomSettings>),
    /// The environment the water reflects (None: the sky's colours).
    WaterReflection(Option<Handle>),
    /// A glow layer.
    GlowCreate {
        /// Its handle.
        handle: Handle,
        /// Near fade, blend, visibility.
        options: g::GlowLayerOptions,
    },
    /// A glow layer's near fade, blend and visibility.
    GlowOptions {
        /// The layer.
        handle: Handle,
        /// The options.
        options: g::GlowLayerOptions,
    },
    /// A glow layer's glows (replaces the list).
    GlowSet {
        /// The layer.
        handle: Handle,
        /// The glows.
        glows: Vec<(g::Glow, g::GlowFacing)>,
    },
    /// A particle system.
    ParticlesCreate {
        /// Its handle.
        handle: Handle,
        /// Capacity, seed, blend, largest step.
        options: g::ParticleSystemOptions,
    },
    /// A particle system's settings and emitters.
    ParticlesConfigure {
        /// The system.
        handle: Handle,
        /// What it is now.
        config: Box<ParticleConfig>,
    },
    /// Particles spawned at once from one emitter.
    ParticlesBurst {
        /// The system.
        handle: Handle,
        /// The emitter.
        emitter: usize,
        /// How many.
        count: u32,
    },
    /// Every particle removed, the clock restarted.
    ParticlesReset(Handle),
    /// A wave field.
    WaveFieldCreate {
        /// Its handle.
        handle: Handle,
        /// Its grid and behaviour.
        options: g::WaveFieldOptions,
    },
    /// A wave field's speed, damping, edge, mask (each when given).
    WaveFieldConfigure {
        /// The field.
        handle: Handle,
        /// Wave speed.
        speed: Option<f32>,
        /// Damping.
        damping: Option<f32>,
        /// Edge.
        edge: Option<g::WaveEdge>,
        /// Mask (Some(None): removed).
        mask: Option<Option<g::WaveMask>>,
    },
    /// A disturbance of a wave field.
    WaveFieldDisturb {
        /// The field.
        handle: Handle,
        /// What.
        disturbance: WaveDisturbance,
    },
    /// A wave field back to still water.
    WaveFieldReset(Handle),
    /// A water surface made or changed.
    WaterSurface {
        /// Its handle.
        handle: Handle,
        /// What it is.
        spec: Box<WaterSurfaceSpec>,
    },
    /// A water mask from a coverage picture.
    WaterMaskCreate {
        /// Its handle.
        handle: Handle,
        /// The coverage.
        coverage: Arc<g::WaterCoverage>,
    },
}

impl EffectCommand {
    /// The bytes this command counts against the queue's capacity (beyond the fixed overhead).
    pub fn bytes(&self) -> u64 {
        match self {
            EffectCommand::AnimatedTextureCreate { frames, .. } => frames.len() as u64,
            EffectCommand::EnvironmentCreate { image, .. } => image.pixels().len() as u64 * 4,
            EffectCommand::LocalLights(l) => l.len() as u64 * 64,
            EffectCommand::GlowSet { glows, .. } => glows.len() as u64 * 80,
            EffectCommand::ParticlesConfigure { config, .. } => config.emitters.len() as u64 * 80,
            EffectCommand::WaterMaskCreate { coverage, .. } => coverage.cells().len() as u64,
            EffectCommand::WaveFieldConfigure { mask: Some(Some(m)), .. } => m.cells().len() as u64 * 4,
            _ => 0,
        }
    }
}

/// What a particle system or wave field reported after the last frame (the C interface's
/// `CbhmdEffectState`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct EffectStateOut {
    /// Seconds simulated.
    pub simulated_time: f64,
    /// Wave field: steps taken in all.
    pub steps_taken: u64,
    /// Particles: spawned in all.
    pub spawned: u32,
    /// Particles: at most this many alive.
    pub alive_at_most: u32,
    /// Wave field: steps in the last frame.
    pub last_step_count: u32,
}

/// The effects' maps from session handles to the scene's ids.
#[derive(Default)]
pub struct Effects {
    pub(super) environments: HashMap<Handle, g::EnvironmentId>,
    /// What each environment was baked at (published for `cbhmd_environment_info`).
    pub(super) environment_info: HashMap<Handle, g::EnvironmentInfo>,
    pub(super) glows: HashMap<Handle, g::GlowLayerId>,
    pub(super) particles: HashMap<Handle, g::ParticleSystemId>,
    pub(super) wave_fields: HashMap<Handle, g::WaveFieldId>,
    pub(super) water_surfaces: HashMap<Handle, g::WaterSurfaceId>,
    pub(super) water_masks: HashMap<Handle, (g::WaterMaskId, Arc<g::WaterCoverage>)>,
    /// The specs of the water surfaces, made again when a field or mask they name changes.
    pub(super) water_specs: HashMap<Handle, WaterSurfaceSpec>,
}

impl SceneBridge {
    fn environment_id(&self, h: Handle) -> Result<g::EnvironmentId, String> {
        self.effects.environments.get(&h).copied().ok_or_else(|| format!("environment {:#x} does not exist (destroyed, or its creation failed)", h.0))
    }

    /// The image-based light (None: the hemisphere ambient again).
    pub(super) fn image_lighting(&mut self, light: Option<(Handle, f32, f32)>) -> Result<(), String> {
        let resolved = match light {
            Some((h, intensity, rotation)) => Some(g::ImageLighting { environment: self.environment_id(h)?, intensity, rotation }),
            None => None,
        };
        if let Some(scene) = self.scene.as_mut() {
            scene.set_image_lighting(resolved);
        }
        Ok(())
    }

    /// The environment shown as the sky (None: the gradient or no sky, as the sky settings say).
    pub(super) fn skybox(&mut self, sky: Option<(Handle, f32, f32, f32)>) -> Result<(), String> {
        let resolved = match sky {
            Some((h, blur, intensity, rotation)) => Some(g::Skybox { environment: self.environment_id(h)?, blur, intensity, rotation }),
            None => None,
        };
        if let Some(scene) = self.scene.as_mut() {
            scene.set_skybox(resolved);
        }
        Ok(())
    }

    fn water_surface_of(&self, spec: &WaterSurfaceSpec) -> Result<g::WaterSurface, String> {
        let mut surface = spec.surface.clone();
        surface.field = match spec.field {
            None => None,
            Some((h, size, height_scale, displace)) => {
                let source = if let Some(id) = self.effects.wave_fields.get(&h) {
                    g::WaterFieldSource::WaveField(*id)
                } else if let Some(id) = self.textures.get(&h) {
                    g::WaterFieldSource::Texture(*id)
                } else {
                    return Err(format!("the water surface's field {:#x} does not exist (destroyed, or its creation failed)", h.0));
                };
                Some(g::WaterField { source, size, height_scale, displace })
            }
        };
        surface.mask = match spec.mask {
            None => None,
            Some((h, threshold)) => {
                let mut mask = if let Some((id, coverage)) = self.effects.water_masks.get(&h) {
                    g::WaterMask::of_coverage(*id, coverage)
                } else if let Some(id) = self.textures.get(&h) {
                    g::WaterMask::of_texture(*id)
                } else {
                    return Err(format!("the water surface's mask {:#x} does not exist (destroyed, or its creation failed)", h.0));
                };
                mask.threshold = threshold.clamp(0.0, 0.99);
                Some(mask)
            }
        };
        Ok(surface)
    }

    /// Applies one effects command (the update stage).
    pub(super) fn apply_effect(&mut self, command: EffectCommand, shared: &Shared) -> Result<(), String> {
        match command {
            EffectCommand::AnimatedTextureCreate { handle, width, height, frames, options } => {
                let Some(scene) = self.scene.as_mut() else { return Ok(()) };
                let frame_bytes = width as usize * height as usize * 4;
                let list: Vec<&[u8]> = frames.chunks_exact(frame_bytes.max(1)).collect();
                match scene.create_animated_texture(width, height, &list, &options) {
                    Ok(id) => {
                        self.textures.insert(handle, id);
                        shared.mark_ready(handle);
                    }
                    Err(e) => {
                        shared.mark_failed(handle, &format!("the animated texture could not be made: {e}"));
                    }
                }
            }
            EffectCommand::AnimatedTextureLoop { handle, loop_mode, restart } => {
                let (Some(scene), Some(id)) = (self.scene.as_mut(), self.textures.get(&handle).copied()) else { return Ok(()) };
                if !scene.set_animated_texture_loop_mode(id, loop_mode) {
                    return Err(format!("texture {:#x} is not an animated texture", handle.0));
                }
                if restart {
                    scene.restart_animated_texture(id);
                }
            }
            EffectCommand::LocalLights(lights) => {
                if let Some(scene) = self.scene.as_mut() {
                    scene.set_local_lights(&lights);
                }
            }
            EffectCommand::Shadows(shadows) => {
                if let Some(scene) = self.scene.as_mut() {
                    scene.set_shadows(shadows);
                }
            }
            EffectCommand::EnvironmentCreate { handle, image, options } => {
                let Some(scene) = self.scene.as_mut() else { return Ok(()) };
                let id = scene.create_environment(&image, Some(&options));
                if let Some(info) = scene.environment_info(id) {
                    self.effects.environment_info.insert(handle, info);
                }
                self.effects.environments.insert(handle, id);
                shared.mark_ready(handle);
            }
            EffectCommand::EnvironmentProcedural { handle, sky, options } => {
                let Some(scene) = self.scene.as_mut() else { return Ok(()) };
                let id = scene.create_procedural_sky(&sky, Some(&options));
                if let Some(info) = scene.environment_info(id) {
                    self.effects.environment_info.insert(handle, info);
                }
                self.effects.environments.insert(handle, id);
                shared.mark_ready(handle);
            }
            EffectCommand::Bloom(bloom) => {
                if let Some(scene) = self.scene.as_mut() {
                    scene.set_bloom(bloom);
                }
            }
            EffectCommand::WaterReflection(environment) => {
                let resolved = match environment {
                    Some(h) => Some(g::ImageLighting::new(self.environment_id(h)?)),
                    None => None,
                };
                if let Some(scene) = self.scene.as_mut() {
                    scene.set_water_reflection_environment(resolved);
                }
            }
            EffectCommand::GlowCreate { handle, options } => {
                let Some(scene) = self.scene.as_mut() else { return Ok(()) };
                let id = scene.create_glow_layer();
                scene.set_glow_layer_options(id, options);
                self.effects.glows.insert(handle, id);
                shared.mark_ready(handle);
            }
            EffectCommand::GlowOptions { handle, options } => {
                let (Some(scene), Some(id)) = (self.scene.as_mut(), self.effects.glows.get(&handle).copied()) else { return Ok(()) };
                scene.set_glow_layer_options(id, options);
            }
            EffectCommand::GlowSet { handle, glows } => {
                let (Some(scene), Some(id)) = (self.scene.as_mut(), self.effects.glows.get(&handle).copied()) else { return Ok(()) };
                scene.set_glows(id, &glows);
            }
            EffectCommand::ParticlesCreate { handle, options } => {
                let Some(scene) = self.scene.as_mut() else { return Ok(()) };
                match scene.create_particle_system(&options) {
                    Ok(id) => {
                        self.effects.particles.insert(handle, id);
                        shared.mark_ready(handle);
                    }
                    Err(e) => shared.mark_failed(handle, &format!("the particle system could not be made: {e}")),
                }
            }
            EffectCommand::ParticlesConfigure { handle, config } => {
                let texture = match config.texture {
                    Some(t) => Some(self.textures.get(&t).copied().ok_or_else(|| format!("the particles' texture {:#x} does not exist (destroyed, or its creation failed)", t.0))?),
                    None => None,
                };
                let (Some(scene), Some(id)) = (self.scene.as_mut(), self.effects.particles.get(&handle).copied()) else { return Ok(()) };
                scene.set_particle_settings(id, config.settings);
                scene.set_particle_stretch(id, config.stretch);
                scene.set_particles_lit(id, config.lit);
                scene.set_particle_system_visible(id, config.visible);
                scene.set_particle_texture(id, texture).map_err(|e| format!("the particles' texture: {e}"))?;
                // The emitter list: the existing ones changed in place, new ones added, extra
                // ones removed from the end (the first always stays).
                let have = scene.particle_system_info(id).map_or(0, |i| i.emitters);
                for (i, emitter) in config.emitters.iter().enumerate() {
                    if i < have {
                        scene.set_particle_emitter(id, i, *emitter);
                    } else {
                        scene.add_particle_emitter(id, *emitter).map_err(|e| format!("a particle emitter could not be added: {e}"))?;
                    }
                }
                for i in (config.emitters.len().max(1)..have).rev() {
                    let _ = scene.remove_particle_emitter(id, i);
                }
            }
            EffectCommand::ParticlesBurst { handle, emitter, count } => {
                let (Some(scene), Some(id)) = (self.scene.as_mut(), self.effects.particles.get(&handle).copied()) else { return Ok(()) };
                if !scene.burst_particles(id, emitter, count) {
                    return Err(format!("the particle system has no emitter {emitter}"));
                }
            }
            EffectCommand::ParticlesReset(handle) => {
                let (Some(scene), Some(id)) = (self.scene.as_mut(), self.effects.particles.get(&handle).copied()) else { return Ok(()) };
                scene.reset_particle_system(id);
            }
            EffectCommand::WaveFieldCreate { handle, options } => {
                let Some(scene) = self.scene.as_mut() else { return Ok(()) };
                match scene.create_wave_field(&options) {
                    Ok(id) => {
                        self.effects.wave_fields.insert(handle, id);
                        shared.mark_ready(handle);
                        self.remake_water_using(handle)?;
                    }
                    Err(e) => shared.mark_failed(handle, &format!("the wave field could not be made: {e}")),
                }
            }
            EffectCommand::WaveFieldConfigure { handle, speed, damping, edge, mask } => {
                let (Some(scene), Some(id)) = (self.scene.as_mut(), self.effects.wave_fields.get(&handle).copied()) else { return Ok(()) };
                if let Some(s) = speed {
                    scene.set_wave_field_speed(id, s).map_err(|e| format!("the wave speed: {e}"))?;
                }
                if let Some(d) = damping {
                    scene.set_wave_field_damping(id, d).map_err(|e| format!("the damping: {e}"))?;
                }
                if let Some(e) = edge {
                    scene.set_wave_field_edge(id, e);
                }
                if let Some(m) = mask {
                    scene.set_wave_field_mask(id, m.as_ref()).map_err(|e| format!("the wave mask: {e}"))?;
                }
            }
            EffectCommand::WaveFieldDisturb { handle, disturbance } => {
                let (Some(scene), Some(id)) = (self.scene.as_mut(), self.effects.wave_fields.get(&handle).copied()) else { return Ok(()) };
                match disturbance {
                    WaveDisturbance::Drop(d) => {
                        scene.wave_field_drop(id, d);
                    }
                    WaveDisturbance::Wake(slot, wake) => scene.set_wave_field_wake(id, slot, wake).map_err(|e| format!("a wake: {e}"))?,
                    WaveDisturbance::Rain(rain) => {
                        scene.set_wave_field_rain(id, rain);
                    }
                    WaveDisturbance::StirPress(p, at, stir) => {
                        scene.wave_field_stir_press(id, p, at, &stir);
                    }
                    WaveDisturbance::StirMove(p, at, stir) => {
                        scene.wave_field_stir_move(id, p, at, &stir);
                    }
                    WaveDisturbance::StirRelease(p) => {
                        scene.wave_field_stir_release(id, p);
                    }
                }
            }
            EffectCommand::WaveFieldReset(handle) => {
                let (Some(scene), Some(id)) = (self.scene.as_mut(), self.effects.wave_fields.get(&handle).copied()) else { return Ok(()) };
                scene.reset_wave_field(id);
            }
            EffectCommand::WaterSurface { handle, spec } => {
                let surface = self.water_surface_of(&spec)?;
                self.effects.water_specs.insert(handle, *spec);
                let Some(scene) = self.scene.as_mut() else { return Ok(()) };
                match self.effects.water_surfaces.get(&handle).copied() {
                    Some(id) => {
                        scene.set_water_surface(id, &surface);
                    }
                    None => {
                        let id = scene.create_water_surface(&surface);
                        self.effects.water_surfaces.insert(handle, id);
                        shared.mark_ready(handle);
                    }
                }
                if let Some(why) = scene.water_refusal() {
                    return Err(format!("water is not drawn: {why}"));
                }
            }
            EffectCommand::WaterMaskCreate { handle, coverage } => {
                let Some(scene) = self.scene.as_mut() else { return Ok(()) };
                match scene.create_water_mask(&coverage) {
                    Ok(id) => {
                        self.effects.water_masks.insert(handle, (id, coverage));
                        shared.mark_ready(handle);
                        self.remake_water_using(handle)?;
                    }
                    Err(e) => shared.mark_failed(handle, &format!("the water mask could not be made: {e}")),
                }
            }
        }
        Ok(())
    }

    /// Makes again the water surfaces whose spec names `h` (a field or mask made after them).
    fn remake_water_using(&mut self, h: Handle) -> Result<(), String> {
        let users: Vec<Handle> = self.effects.water_specs.iter().filter(|(_, s)| s.field.is_some_and(|f| f.0 == h) || s.mask.is_some_and(|m| m.0 == h)).map(|(k, _)| *k).collect();
        for user in users {
            let spec = self.effects.water_specs[&user].clone();
            let surface = self.water_surface_of(&spec)?;
            if let (Some(scene), Some(id)) = (self.scene.as_mut(), self.effects.water_surfaces.get(&user).copied()) {
                scene.set_water_surface(id, &surface);
            }
        }
        Ok(())
    }

    /// Destroys an effect's handle; true when it named one.
    pub(super) fn destroy_effect(&mut self, h: Handle) -> bool {
        let scene = self.scene.as_mut();
        if let Some(id) = self.effects.environments.remove(&h) {
            self.effects.environment_info.remove(&h);
            if let Some(scene) = scene {
                scene.destroy_environment(id);
            }
        } else if let Some(id) = self.effects.glows.remove(&h) {
            if let Some(scene) = scene {
                scene.destroy_glow_layer(id);
            }
        } else if let Some(id) = self.effects.particles.remove(&h) {
            if let Some(scene) = scene {
                scene.destroy_particle_system(id);
            }
        } else if let Some(id) = self.effects.wave_fields.remove(&h) {
            if let Some(scene) = scene {
                scene.destroy_wave_field(id);
            }
        } else if let Some(id) = self.effects.water_surfaces.remove(&h) {
            self.effects.water_specs.remove(&h);
            if let Some(scene) = scene {
                scene.destroy_water_surface(id);
            }
        } else if let Some((id, _)) = self.effects.water_masks.remove(&h) {
            if let Some(scene) = scene {
                scene.destroy_water_mask(id);
            }
        } else {
            return false;
        }
        true
    }

    /// The effects' published states after a frame: particle systems and wave fields.
    pub(super) fn effect_states(&self) -> HashMap<Handle, EffectStateOut> {
        let mut out = HashMap::new();
        let Some(scene) = self.scene.as_ref() else { return out };
        for (h, id) in &self.effects.particles {
            if let Some(i) = scene.particle_system_info(*id) {
                out.insert(*h, EffectStateOut { simulated_time: i.simulated_time, spawned: i.spawned, alive_at_most: i.alive_at_most, ..EffectStateOut::default() });
            }
        }
        for (h, id) in &self.effects.wave_fields {
            if let Some(i) = scene.wave_field_info(*id) {
                out.insert(*h, EffectStateOut { simulated_time: i.simulated_time, steps_taken: i.steps_taken, last_step_count: i.last_step_count, ..EffectStateOut::default() });
            }
        }
        out
    }
}

/// A direction given as a light's travel (unit, or +Y down when degenerate).
pub fn unit_or_down(v: Vec3) -> Vec3 {
    v.try_normalize().unwrap_or(Vec3::NEG_Y)
}
