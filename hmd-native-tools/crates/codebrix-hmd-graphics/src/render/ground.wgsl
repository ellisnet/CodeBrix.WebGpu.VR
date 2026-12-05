// The ground: a flat grid with one or two tiled PBR materials (base colour, OpenGL normal map,
// ambient occlusion / roughness / metallic), the second in patches where a smooth value noise
// says so. Diffuse sun and hemisphere ambient, fog and the filmic curve of the model shader (the
// Frame block must match model.wgsl's). An ENDLESS ground's grid is the square -1..1, scaled to
// the frame's endless half-size and centred under the eye every frame; its texture coordinates
// are world positions, so the pattern stays put while the grid moves.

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

struct Ground {
    // x: 1 / primary tile size; y: 1 / secondary tile size; z: 1 / patch size; w: 1 with a
    // secondary material.
    scales: vec4<f32>,
    // The base colour multipliers of the primary and secondary materials (rgb).
    primary_tint: vec4<f32>,
    secondary_tint: vec4<f32>,
    // x: 1 for an endless ground; y: its height.
    placement: vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: Frame;
@group(1) @binding(0) var<uniform> ground: Ground;
@group(1) @binding(1) var primary_base: texture_2d<f32>;
@group(1) @binding(2) var primary_normal: texture_2d<f32>;
@group(1) @binding(3) var primary_arm: texture_2d<f32>;
@group(1) @binding(4) var secondary_base: texture_2d<f32>;
@group(1) @binding(5) var secondary_normal: texture_2d<f32>;
@group(1) @binding(6) var secondary_arm: texture_2d<f32>;
@group(1) @binding(7) var ground_sampler: sampler;

struct VertexOutput {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
};

@vertex
fn vs_ground(@location(0) position: vec3<f32>) -> VertexOutput {
    var world = position;
    if (ground.placement.x > 0.5) {
        // frame.fog.w: the endless ground's half-size in metres.
        world = vec3<f32>(position.x * frame.fog.w + frame.eye.x, ground.placement.y, position.z * frame.fog.w + frame.eye.z);
    }
    var output: VertexOutput;
    output.clip = frame.view_proj * vec4<f32>(world, 1.0);
    output.world = world;
    return output;
}

fn hash(p: vec2<f32>) -> f32 {
    let q = fract(p * vec2<f32>(0.1031, 0.1030));
    let r = q + dot(q, q.yx + vec2<f32>(33.33));
    return fract((r.x + r.y) * r.x);
}

fn value_noise(p: vec2<f32>) -> f32 {
    let cell = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash(cell);
    let b = hash(cell + vec2<f32>(1.0, 0.0));
    let c = hash(cell + vec2<f32>(0.0, 1.0));
    let d = hash(cell + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

// The tone curve: Narkowicz's fit of the ACES filmic curve, or none (clamped) when the scene
// asks for none (frame.horizon.w).

fn finish(rgb: vec3<f32>, world: vec3<f32>) -> vec3<f32> {
    let distance = length(world - frame.eye.xyz);
    let f = clamp((distance - frame.fog.x) * frame.fog.y, 0.0, 1.0);
    let amount = f * f * (3.0 - 2.0 * f) * frame.fog_color.w;
    let fogged = mix(rgb, frame.fog_color.rgb, amount);
    return tone(fogged * frame.eye.w);
}

@fragment
fn fs_ground(input: VertexOutput) -> @location(0) vec4<f32> {
    // u along +x, v along +z: the tangent is +x and the bitangent (towards v = 0) is -z.
    let uv1 = input.world.xz * ground.scales.x;
    var base = textureSample(primary_base, ground_sampler, uv1).rgb * ground.primary_tint.rgb;
    // The normal maps only with normal maps on (frame.sun_color.w): a texture read less.
    let normal_maps = frame.sun_color.w > 0.5;
    var tangent_normal = vec3<f32>(0.0, 0.0, 1.0);
    if (normal_maps) {
        tangent_normal = textureSample(primary_normal, ground_sampler, uv1).xyz * 2.0 - vec3<f32>(1.0);
    }
    var arm = textureSample(primary_arm, ground_sampler, uv1).rgb;
    if (ground.scales.w > 0.5) {
        let p = input.world.xz * ground.scales.z;
        let noise = value_noise(p) * 0.65 + value_noise(p * 2.7 + vec2<f32>(17.0, 5.0)) * 0.35;
        let weight = smoothstep(0.42, 0.58, noise);
        let uv2 = input.world.xz * ground.scales.y;
        let base2 = textureSample(secondary_base, ground_sampler, uv2).rgb * ground.secondary_tint.rgb;
        var normal2 = vec3<f32>(0.0, 0.0, 1.0);
        if (normal_maps) {
            normal2 = textureSample(secondary_normal, ground_sampler, uv2).xyz * 2.0 - vec3<f32>(1.0);
        }
        let arm2 = textureSample(secondary_arm, ground_sampler, uv2).rgb;
        base = mix(base, base2, weight);
        tangent_normal = mix(tangent_normal, normal2, weight);
        arm = mix(arm, arm2, weight);
    }
    var n = vec3<f32>(0.0, 1.0, 0.0);
    if (normal_maps) {
        n = normalize(vec3<f32>(tangent_normal.x, tangent_normal.z, -tangent_normal.y));
    }
    let l = frame.sun_direction.xyz;
    // The sun's shadow on the ground (no cascades in use: fully lit, nothing sampled).
    var sun_light = 1.0;
    if (GROUND_SHADOWS) {
        sun_light = sun_visibility(input.world, vec3<f32>(0.0, 1.0, 0.0));
    }
    var direct = frame.sun_color.rgb * max(dot(n, l), 0.0) * sun_light;
    // Local lights on the ground: diffuse, the model shader's falloff and cone.
    let count = select(0u, min(u32(lights.count.x), 16u), GROUND_LIGHTS);
    for (var index = 0u; index < count; index = index + 1u) {
        let light = lights.lights[index];
        let to_light = light.position.xyz - input.world;
        let distance = length(to_light);
        let ll = to_light / max(distance, 1e-6);
        var attenuation = local_falloff(distance, light.position.w);
        if (light.color.w > 0.5) {
            attenuation *= local_cone(dot(-ll, light.direction.xyz), light.extra.x, light.direction.w);
        }
        // A shadowed spotlight's shadow (its layer in extra.y; below 0: none).
        if (GROUND_SHADOWS && light.extra.y >= 0.0 && attenuation > 0.0) {
            attenuation *= spot_shadow_light(u32(light.extra.y), input.world + vec3<f32>(0.0, 1.0, 0.0) * light.extra.z * distance);
        }
        direct += light.color.rgb * attenuation * max(dot(n, ll), 0.0);
    }
    let up = ambient_up(vec2<f32>(frame.sky_ambient.w, frame.ground_ambient.w));
    let t = clamp(dot(n, up) * 0.5 + 0.5, 0.0, 1.0);
    var ambient = mix(frame.ground_ambient.rgb, frame.sky_ambient.rgb, t) * arm.r;
    // With image-based light the ground's ambient is the environment's irradiance from above.
    if (GROUND_IMAGE) {
        ambient = environment_irradiance(n) * arm.r;
    }
    let color = base * (direct + ambient);
    return vec4<f32>(finish(color, input.world), 1.0);
}

// The frame's tone operator (tone.wgsl).
fn tone(x: vec3<f32>) -> vec3<f32> {
    // TONE: 0 the frame's operator (read per pixel), else the pipeline's (number + 1).
    if (TONE == 0u) {
        return tone_operator(x, u32(frame.horizon.w + 0.5));
    }
    return tone_operator(x, TONE - 1u);
}
