// Image-based light from an environment (models and the ground; appended to their shaders):
// the irradiance cube for diffuse light, the prefiltered cube and the BRDF table for specular
// (the split sum with multiple-scattering compensation, as the WebPlatform PBR shader does). The
// frame's `environment`: x 1 when on, y intensity, z the prefiltered map's last mip, w the
// environment's turn about +Y. Bound always (1 x 1 stand-ins while off).

@group(0) @binding(7) var irradiance_map: texture_cube<f32>;
@group(0) @binding(8) var prefiltered_map: texture_cube<f32>;
@group(0) @binding(9) var brdf_lut: texture_2d<f32>;
@group(0) @binding(10) var environment_sampler: sampler;

// World direction -> environment direction (the environment turns by frame.environment.w).
fn to_environment(direction: vec3<f32>) -> vec3<f32> {
    let c = cos(frame.environment.w);
    let s = sin(frame.environment.w);
    return vec3<f32>(c * direction.x - s * direction.z, direction.y, s * direction.x + c * direction.z);
}

fn environment_irradiance(n: vec3<f32>) -> vec3<f32> {
    return textureSampleLevel(irradiance_map, environment_sampler, to_environment(n), 0.0).rgb * frame.environment.y;
}

// The ambient light of a metallic-roughness surface from the environment (diffuse and, with
// `specular`, the reflection).
fn image_light(n: vec3<f32>, v: vec3<f32>, n_dot_v: f32, diffuse_color: vec3<f32>, f0: vec3<f32>, roughness: f32, specular: bool) -> vec3<f32> {
    let irradiance = environment_irradiance(n);
    if (!specular) {
        return irradiance * diffuse_color;
    }
    let r = reflect(-v, n);
    let prefiltered = textureSampleLevel(prefiltered_map, environment_sampler, to_environment(r), roughness * frame.environment.z).rgb * frame.environment.y;
    let scale_bias = textureSampleLevel(brdf_lut, environment_sampler, vec2<f32>(n_dot_v, roughness), 0.0).rg;
    // Split-sum single scattering plus multiple-scattering energy compensation (Fdez-Aguera
    // 2019): a white furnace stays white for every roughness and metalness.
    let single = f0 * scale_bias.x + vec3<f32>(scale_bias.y);
    let multiple_energy = 1.0 - (scale_bias.x + scale_bias.y);
    let average_f = f0 + (vec3<f32>(1.0) - f0) / 21.0;
    let multiple = single * average_f / (vec3<f32>(1.0) - multiple_energy * average_f);
    let diffuse_weight = diffuse_color * (vec3<f32>(1.0) - single - multiple * multiple_energy);
    return irradiance * diffuse_weight + irradiance * multiple * multiple_energy + prefiltered * single;
}
