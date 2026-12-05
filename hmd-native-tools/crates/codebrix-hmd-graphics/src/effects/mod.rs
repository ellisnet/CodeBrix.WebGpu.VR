//! Effects: glow layers - soft additive (or transparent) quads in the 3D
//! scene, facing EACH EYE or fixed in the scene, pulsing on the GPU from the scene time, faded
//! near the viewer - drawn with the WebPlatform glow shader (unchanged); and particle systems,
//! simulated by one compute step per frame and drawn with the same shader's particle and lit
//! entry points in each eye.
//!
//! RETAINED: a layer holds a list of glows ([`crate::Scene::set_glows`]) that is drawn every
//! frame until it is replaced (C#'s `Begin`/`Add`/`End` fill the list and send it once). Camera
//! facing means facing each eye: the quad's corners are offset in that eye's view space.

mod glow;
mod particle_math;
mod particles;

pub use glow::{Glow, GlowBlend, GlowFacing, GlowLayerOptions, GlowNearFade, GlowPulse};
pub(crate) use glow::GlowRenderer;
pub use particles::{EmitterShape, MAX_PARTICLE_CAPACITY, MAX_PARTICLE_EMITTERS, ParticleEmitter, ParticleSettings, ParticleStretch, ParticleSystemInfo, ParticleSystemOptions};
pub(crate) use particles::ParticleRenderer;
