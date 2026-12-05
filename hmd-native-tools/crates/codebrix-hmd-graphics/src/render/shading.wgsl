// Shading shared by the model, ground and lit-mesh shaders (appended to each of them; WGSL
// declarations may come in any order): the frame's local lights and its shadow maps. Every
// pipeline that uses these has them at group 0, bindings 3 to 6.

// The hemisphere ambient's up direction from its folded form (the frame block's
// `sky_ambient.w`, `ground_ambient.w`; settings.rs `Lighting::up_folded`): (0, 0) is +Y.
fn ambient_up(folded: vec2<f32>) -> vec3<f32> {
    var v = vec3<f32>(folded.x, 1.0 - abs(folded.x) - abs(folded.y), folded.y);
    if (v.y < 0.0) {
        let s = select(vec2<f32>(-1.0), vec2<f32>(1.0), folded >= vec2<f32>(0.0));
        v = vec3<f32>((1.0 - abs(folded.y)) * s.x, v.y, (1.0 - abs(folded.x)) * s.y);
    }
    return normalize(v);
}

// The local lights chosen for this frame (both eyes), see lighting/local_lights.rs.
struct LocalLight {
    // xyz: where it is; w: 1 / range (0: no end).
    position: vec4<f32>,
    // rgb: colour times intensity; w: 1 for a spotlight.
    color: vec4<f32>,
    // xyz: the spotlight's axis (unit); w: cos(outer angle).
    direction: vec4<f32>,
    // x: cos(inner angle); y: shadow layer (below 0: none); z: the shadow test's normal offset
    // per metre of distance; w: unused.
    extra: vec4<f32>,
};

struct Lights {
    // x: how many of `lights` are used.
    count: vec4<f32>,
    lights: array<LocalLight, 16>,
};

@group(0) @binding(3) var<uniform> lights: Lights;

// ------------------------------------------------------------------------------ shadows
// The shadow maps of the frame (render/shadows.rs): layers 0..3 the sun's cascades, layers 4..7
// the shadowed spotlights. `count.x` cascades in use (0: no sun shadow), `count.y` the PCF grid
// (1 to 3 samples a side), `count.z` the normal offset in texels, `count.w` 1 / map size.
struct Shadows {
    count: vec4<f32>,
    // The far distance of each cascade (from the point between the eyes).
    splits: vec4<f32>,
    // The centre the cascade distances are measured from (xyz).
    origin: vec4<f32>,
    // Each cascade's world size per texel (x..w), for the normal offset.
    texel_world: vec4<f32>,
    matrices: array<mat4x4<f32>, 8>,
    // x: the sun shadow's strength; y: the spotlights' shadow strength; z: the cascades' blend
    // band (a share of each cascade's depth); w: 1 with a region.
    params: vec4<f32>,
    // The region's lowest and highest corners (xyz): outside it nothing is in the sun's shadow.
    region_min: vec4<f32>,
    region_max: vec4<f32>,
};

@group(0) @binding(4) var<uniform> shadows: Shadows;
@group(0) @binding(5) var shadow_maps: texture_depth_2d_array;
@group(0) @binding(6) var shadow_sampler: sampler_comparison;

// The light a shadow map lets through at a world point: a grid of filtered comparisons one texel
// apart (1 to 3 a side). Points outside the map are lit.
fn shadow_light(layer: u32, world: vec3<f32>) -> f32 {
    let clip = shadows.matrices[layer] * vec4<f32>(world, 1.0);
    let ndc = clip.xyz / clip.w;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    let lit_outside = any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) || ndc.z > 1.0 || ndc.z < 0.0;
    let grid = i32(shadows.count.y);
    let texel = shadows.count.w;
    let start = -0.5 * f32(grid - 1);
    var sum = 0.0;
    for (var y = 0; y < grid; y = y + 1) {
        for (var x = 0; x < grid; x = x + 1) {
            let offset = vec2<f32>(start + f32(x), start + f32(y)) * texel;
            sum += textureSampleCompareLevel(shadow_maps, shadow_sampler, uv + offset, i32(layer), ndc.z);
        }
    }
    return select(sum / f32(grid * grid), 1.0, lit_outside);
}

// A spotlight's shadow at a world point (its strength applied).
fn spot_shadow_light(layer: u32, world: vec3<f32>) -> f32 {
    return mix(1.0, shadow_light(layer, world), shadows.params.y);
}

// One cascade's light at a world point, offset along the normal by a few texels of that
// cascade (no shadow acne on slopes).
fn cascade_light(c: u32, world: vec3<f32>, n: vec3<f32>) -> f32 {
    return shadow_light(c, world + n * shadows.count.z * shadows.texel_world[c]);
}

// The sun's light at a world point with normal `n` (1 outside the shadowed distance or the
// region): the cascade its distance picks, blended into the next one in the far share
// `params.z` of its depth (the last one fading out towards the reach), at the shadow's strength.
fn sun_visibility(world: vec3<f32>, n: vec3<f32>) -> f32 {
    let cascades = u32(shadows.count.x);
    if (cascades == 0u) {
        return 1.0;
    }
    if (shadows.params.w > 0.5 && (any(world < shadows.region_min.xyz) || any(world > shadows.region_max.xyz))) {
        return 1.0;
    }
    let distance = length(world - shadows.origin.xyz);
    var start = 0.0;
    for (var c = 0u; c < cascades; c = c + 1u) {
        let end = shadows.splits[c];
        if (distance < end) {
            var light = cascade_light(c, world, n);
            let band = shadows.params.z * (end - start);
            if (band > 0.0) {
                let weight = clamp((distance - (end - band)) / band, 0.0, 1.0);
                if (weight > 0.0) {
                    var next = 1.0;
                    if (c + 1u < cascades) {
                        next = cascade_light(c + 1u, world, n);
                    }
                    light = mix(light, next, weight);
                }
            }
            return mix(1.0, light, shadows.params.x);
        }
        start = end;
    }
    return 1.0;
}

// A local light's distance curve: the inverse square, eased to exactly zero at the range.
fn local_falloff(distance: f32, inverse_range: f32) -> f32 {
    let x = distance * inverse_range;
    let x2 = x * x;
    let window = clamp(1.0 - x2 * x2, 0.0, 1.0);
    let d = max(distance, 0.01);
    return window * window / (d * d);
}

// A spotlight's cone: 1 inside the inner cone, 0 outside the outer one, a smooth step between.
fn local_cone(cosine: f32, cos_inner: f32, cos_outer: f32) -> f32 {
    let t = clamp((cosine - cos_outer) / max(cos_inner - cos_outer, 1e-4), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}
