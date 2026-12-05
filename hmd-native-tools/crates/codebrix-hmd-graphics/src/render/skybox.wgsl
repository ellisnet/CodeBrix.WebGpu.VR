// The environment as a skybox (the WebPlatform skybox, drawn in each eye where nothing else was
// drawn): a full-screen triangle at the far plane; each pixel's direction from the eye picks the
// environment's radiance (sharp) or its prefiltered map (blurred), turned about +Y, times the
// intensity and the exposure, then the frame's tone operator. Fog is not applied (as the
// gradient sky is the fog's own colour at the horizon; a skybox shows the environment).

struct Frame {
    view_proj: mat4x4<f32>,
    inverse_view_proj: mat4x4<f32>,
    eye: vec4<f32>,
    sun_direction: vec4<f32>,
    sun_color: vec4<f32>,
    sky_ambient: vec4<f32>,
    ground_ambient: vec4<f32>,
    fog_color: vec4<f32>,
    fog: vec4<f32>,
    zenith: vec4<f32>,
    horizon: vec4<f32>,
    environment: vec4<f32>,
};

struct Skybox {
    // x: intensity; y: turn about +Y (radians); z: 1 for the blurred (prefiltered) map; w: unused.
    params: vec4<f32>,
    // x: the radiance mip to show (sharp); y: the prefiltered mip (blurred).
    lods: vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: Frame;
@group(1) @binding(0) var<uniform> skybox: Skybox;
@group(1) @binding(1) var radiance: texture_cube<f32>;
@group(1) @binding(2) var prefiltered: texture_cube<f32>;
@group(1) @binding(3) var skybox_sampler: sampler;

struct SkyboxOutput {
    @builtin(position) clip: vec4<f32>,
    @location(0) far: vec4<f32>,
};

@vertex
fn vs_skybox(@builtin(vertex_index) index: u32) -> SkyboxOutput {
    let xy = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u)) * 2.0 - vec2<f32>(1.0);
    var output: SkyboxOutput;
    output.clip = vec4<f32>(xy, 1.0, 1.0);
    output.far = frame.inverse_view_proj * vec4<f32>(xy, 1.0, 1.0);
    return output;
}

@fragment
fn fs_skybox(input: SkyboxOutput) -> @location(0) vec4<f32> {
    let world = normalize(input.far.xyz / input.far.w - frame.eye.xyz);
    let c = cos(skybox.params.y);
    let s = sin(skybox.params.y);
    let d = vec3<f32>(c * world.x - s * world.z, world.y, s * world.x + c * world.z);
    var color: vec3<f32>;
    if (skybox.params.z > 0.5) {
        color = textureSampleLevel(prefiltered, skybox_sampler, d, skybox.lods.y).rgb;
    } else {
        color = textureSampleLevel(radiance, skybox_sampler, d, skybox.lods.x).rgb;
    }
    return vec4<f32>(tone(color * skybox.params.x * frame.eye.w), 1.0);
}

// The frame's tone operator (tone.wgsl).
fn tone(x: vec3<f32>) -> vec3<f32> {
    return tone_operator(x, u32(frame.horizon.w + 0.5));
}
