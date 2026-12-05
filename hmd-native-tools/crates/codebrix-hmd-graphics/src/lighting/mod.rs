//! Lights beside the sun: point lights and spotlights ([`LocalLight`]).

mod local_lights;

pub use local_lights::{DirectionalLight, LocalLight, MAX_LOCAL_LIGHTS, MAX_SHADOWED_SPOTLIGHTS, PointLight, SpotLight};
pub(crate) use local_lights::select_local_lights;
