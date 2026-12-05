// The model shader. Variants are made by WGSL `const` booleans put in front of this source
// (SKINNED, MASK, A2C, BLEND, DOUBLE_SIDED, FOLIAGE, NORMAL_MAP, UNLIT, PREPASSED: drawn after a
// depth pre-pass that did the alpha test; SLOT_UV: every texture slot has its own transform and
// texture-coordinate set; UV1: the TEXCOORD_1 stream is bound; MORPHED: morph targets are
// applied with per-record weights). The vertex entry point `vs_main` is generated with the
// variant (render/gpu.rs), because the vertex inputs it takes differ by variant; it calls
// `transform`. The metallic-roughness functions are Schlick Fresnel,
// the GGX distribution, height-correlated Smith visibility and the analytic environment BRDF.
// Lighting is one directional sun and a hemisphere ambient; foliage is lit as thin leaves;
// distance fog into the horizon colour; a filmic curve; the sRGB target encodes the output.

const PI: f32 = 3.14159265358979;

struct Frame {
    view_proj: mat4x4<f32>,
    inverse_view_proj: mat4x4<f32>,
    // xyz: the eye; w: exposure.
    eye: vec4<f32>,
    // xyz: towards the sun (unit); w: 1 with specular highlights.
    sun_direction: vec4<f32>,
    // rgb: the sun's light; w: 1 with normal maps.
    sun_color: vec4<f32>,
    sky_ambient: vec4<f32>,
    ground_ambient: vec4<f32>,
    // rgb: the fog and horizon colour; w: the most fog.
    fog_color: vec4<f32>,
    // x: fog start; y: 1 / (end - start); z: scene time (wrapped); w: the endless ground's
    // half-size.
    fog: vec4<f32>,
    // rgb: the sky straight up; w: 1 with the sun's disc and glow in the sky.
    zenith: vec4<f32>,
    // rgb: the sky at the horizon; w: the tone operator (tone.wgsl: 0 clamp, 1 filmic, 2 ACES
    // fitted, 3 Khronos PBR Neutral, 4 Reinhard, 5 none - the HDR path, the post pass maps it).
    horizon: vec4<f32>,
    // Image-based light (environment.wgsl): x 1 when on; y intensity; z the prefiltered map's
    // last mip; w the environment's turn about +Y (radians).
    environment: vec4<f32>,
};

struct Material {
    base_color: vec4<f32>,
    // rgb: emissive factor times strength; w: alpha cutoff.
    emissive: vec4<f32>,
    // x: metallic; y: roughness; z: normal scale; w: occlusion strength.
    params: vec4<f32>,
    // The base colour slot's texture-coordinate transform (applied to every slot unless
    // SLOT_UV): rows.
    uv_row0: vec4<f32>,
    uv_row1: vec4<f32>,
    // x: has an occlusion texture; y: unlit; z, w: unused.
    flags: vec4<f32>,
    // SLOT_UV: the transforms (two rows each) of the metallic-roughness, normal, occlusion and
    // emissive slots, then each slot's texture-coordinate set (0 or 1): x base, y metallic-
    // roughness, z normal, w occlusion; and in `sets1.x` the emissive slot's.
    mr_rows: array<vec4<f32>, 2>,
    normal_rows: array<vec4<f32>, 2>,
    occlusion_rows: array<vec4<f32>, 2>,
    emissive_rows: array<vec4<f32>, 2>,
    sets: vec4<f32>,
    sets1: vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: Frame;
// Joint matrices as three rows each (affine), model space.
@group(0) @binding(1) var<storage, read> joints: array<vec4<f32>>;
// MORPHED: every record's morph weights (from the record's weight base).
@group(0) @binding(2) var<storage, read> morph_weights: array<f32>;

@group(1) @binding(0) var<uniform> material: Material;
@group(1) @binding(1) var base_texture: texture_2d<f32>;
@group(1) @binding(2) var metallic_roughness_texture: texture_2d<f32>;
@group(1) @binding(3) var normal_texture: texture_2d<f32>;
@group(1) @binding(4) var occlusion_texture: texture_2d<f32>;
@group(1) @binding(5) var emissive_texture: texture_2d<f32>;
@group(1) @binding(6) var material_sampler: sampler;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) tangent: vec4<f32>,
    @location(3) uv: vec2<f32>,
    @location(4) color: vec4<f32>,
    // The instance record (64 bytes): the model matrix as three rows, tint, highlight, joint
    // base. In memory the highlight (f16 x 4) comes before the tint (unorm8 x 4); see gpu.rs.
    @location(5) row0: vec4<f32>,
    @location(6) row1: vec4<f32>,
    @location(7) row2: vec4<f32>,
    @location(8) tint: vec4<f32>,
    @location(9) highlight: vec4<f32>,
    @location(10) joint_base: u32,
};

struct VertexOutput {
    // Invariant: the depth pre-pass and the shading draw after it compute the same depth.
    @builtin(position) @invariant clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) tangent: vec4<f32>,
    @location(3) uv: vec2<f32>,
    @location(4) color: vec4<f32>,
    @location(5) @interpolate(flat) tint: vec4<f32>,
    // rgb: the highlight (light added on top); w: the instance's emissive strength (multiplies
    // the material's emission; 1 as the material says).
    @location(6) @interpolate(flat) highlight: vec4<f32>,
    // SLOT_UV: the untransformed TEXCOORD_0 (in `uv`) and TEXCOORD_1 here.
    @location(7) uv1: vec2<f32>,
    // The record's flags (the top 11 bits of its joint-base word): bit 0 set = the instance does
    // NOT receive shadows; bits 1-10 = a level-of-detail fade's dither code (0: none; see
    // `dither_keeps`).
    @location(8) @interpolate(flat) flags: u32,
};


fn joint_row(joint: u32, row: u32) -> vec4<f32> {
    return joints[joint * 3u + row];
}

fn transform(input: VertexInput, joint_indices: vec4<u32>, joint_weights: vec4<f32>, uv1: vec2<f32>, morph: vec2<u32>, vertex: u32) -> VertexOutput {
    var position = vec4<f32>(input.position, 1.0);
    var normal = input.normal;
    var tangent = input.tangent.xyz;
    // Morph targets before skinning (glTF order); `apply_morph` is generated with the variant
    // (render/gpu.rs): only MORPHED variants read the model's deltas (bind group 2).
    apply_morph(&position, &normal, morph, vertex);
    if (SKINNED) {
        let base = input.joint_base & JOINT_BASE_MASK;
        // Weights are 16-bit: renormalised so that the skinned position is exact.
        let w = joint_weights / max(joint_weights.x + joint_weights.y + joint_weights.z + joint_weights.w, 1e-6);
        let j = joint_indices + vec4<u32>(base);
        let r0 = w.x * joint_row(j.x, 0u) + w.y * joint_row(j.y, 0u) + w.z * joint_row(j.z, 0u) + w.w * joint_row(j.w, 0u);
        let r1 = w.x * joint_row(j.x, 1u) + w.y * joint_row(j.y, 1u) + w.z * joint_row(j.z, 1u) + w.w * joint_row(j.w, 1u);
        let r2 = w.x * joint_row(j.x, 2u) + w.y * joint_row(j.y, 2u) + w.z * joint_row(j.z, 2u) + w.w * joint_row(j.w, 2u);
        position = vec4<f32>(dot(r0, position), dot(r1, position), dot(r2, position), 1.0);
        let skin_basis = transpose(mat3x3<f32>(r0.xyz, r1.xyz, r2.xyz));
        normal = skin_basis * normal;
        tangent = skin_basis * tangent;
    }
    let world = vec3<f32>(dot(input.row0, position), dot(input.row1, position), dot(input.row2, position));
    // The model matrix's 3 x 3 part (columns) and its cofactor matrix for the normals.
    let basis = transpose(mat3x3<f32>(input.row0.xyz, input.row1.xyz, input.row2.xyz));
    // The cofactor matrix is the determinant times the inverse transpose: it transforms normals
    // under non-uniform scale without an inverse, but a mirroring transform (negative
    // determinant) would turn them inward, so its sign is taken out.
    let cofactor = mat3x3<f32>(cross(basis[1], basis[2]), cross(basis[2], basis[0]), cross(basis[0], basis[1])) * sign(determinant(basis));
    var output: VertexOutput;
    output.clip = frame.view_proj * vec4<f32>(world, 1.0);
    output.world = world;
    output.normal = cofactor * normal;
    output.tangent = vec4<f32>(basis * tangent, input.tangent.w);
    if (SLOT_UV) {
        output.uv = input.uv;
        output.uv1 = uv1;
    } else {
        let uv = vec3<f32>(input.uv, 1.0);
        output.uv = vec2<f32>(dot(material.uv_row0.xyz, uv), dot(material.uv_row1.xyz, uv));
        output.uv1 = vec2<f32>(0.0);
    }
    output.color = input.color;
    output.tint = input.tint;
    output.highlight = input.highlight;
    output.flags = input.joint_base >> 21u;
    return output;
}

// The joint base's bits in a record's last word (the top 11 bits are the record's flags).
const JOINT_BASE_MASK: u32 = 0x1FFFFFu;

// A level-of-detail fade's dither (DITHER variants only): an 8 x 8 ordered (Bayer) matrix gives
// every pixel a rank 0..63; code 0x100 | k (the level coming in) keeps the ranks below k, code
// 0x200 | k (the level going out) keeps the ranks from k up, so the two levels of a cross-fade
// together cover every pixel exactly once. Integer arithmetic only (the managed side's
// LodDither does the same).
fn dither_keeps(code: u32, pixel: vec2<f32>) -> bool {
    if (code == 0u) {
        return true;
    }
    let x = u32(pixel.x) & 7u;
    let y = u32(pixel.y) & 7u;
    let v = x ^ y;
    let rank = ((v & 1u) << 5u) | ((y & 1u) << 4u) | ((v & 2u) << 2u) | ((y & 2u) << 1u) | ((v & 4u) >> 1u) | ((y & 4u) >> 2u);
    let step = code & 0xFFu;
    if ((code & 0x100u) != 0u) {
        return rank < step;
    }
    return rank >= step;
}

fn fresnel_schlick(f0: vec3<f32>, cosine: f32) -> vec3<f32> {
    return f0 + (vec3<f32>(1.0) - f0) * pow(clamp(1.0 - cosine, 0.0, 1.0), 5.0);
}

fn distribution_ggx(n_dot_h: f32, alpha: f32) -> f32 {
    let alpha2 = alpha * alpha;
    let f = n_dot_h * n_dot_h * (alpha2 - 1.0) + 1.0;
    return alpha2 / (PI * f * f);
}

fn visibility_smith(n_dot_l: f32, n_dot_v: f32, alpha: f32) -> f32 {
    let alpha2 = alpha * alpha;
    let ggx_v = n_dot_l * sqrt(n_dot_v * n_dot_v * (1.0 - alpha2) + alpha2);
    let ggx_l = n_dot_v * sqrt(n_dot_l * n_dot_l * (1.0 - alpha2) + alpha2);
    let sum = ggx_v + ggx_l;
    return select(0.0, 0.5 / sum, sum > 0.0);
}

fn environment_brdf_approx(f0: vec3<f32>, roughness: f32, n_dot_v: f32) -> vec3<f32> {
    let c0 = vec4<f32>(-1.0, -0.0275, -0.572, 0.022);
    let c1 = vec4<f32>(1.0, 0.0425, 1.04, -0.04);
    let r = roughness * c0 + c1;
    let a004 = min(r.x * r.x, exp2(-9.28 * n_dot_v)) * r.x + r.y;
    let ab = vec2<f32>(-1.04, 1.04) * a004 + r.zw;
    return f0 * ab.x + vec3<f32>(ab.y);
}

// What local light `index` brings to a point, as a factor of its colour (falloff and cone),
// and the direction towards it.
fn local_light_at(index: u32, world: vec3<f32>) -> vec4<f32> {
    let light = lights.lights[index];
    let to_light = light.position.xyz - world;
    let distance = length(to_light);
    let l = to_light / max(distance, 1e-6);
    var attenuation = local_falloff(distance, light.position.w);
    if (light.color.w > 0.5) {
        attenuation *= local_cone(dot(-l, light.direction.xyz), light.extra.x, light.direction.w);
    }
    return vec4<f32>(l, attenuation);
}

// The metallic-roughness BRDF lit by one light of colour `light` from direction `l`.
fn direct_light(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, light: vec3<f32>, n_dot_v: f32, diffuse_color: vec3<f32>, f0: vec3<f32>, roughness: f32) -> vec3<f32> {
    let n_dot_l = dot(n, l);
    if (n_dot_l <= 0.0) {
        return vec3<f32>(0.0);
    }
    if (frame.sun_direction.w > 0.5) {
        let alpha = max(roughness * roughness, 0.0001);
        let h = normalize(l + v);
        let v_dot_h = clamp(dot(v, h), 0.0, 1.0);
        let n_dot_h = clamp(dot(n, h), 0.0, 1.0);
        let f = fresnel_schlick(f0, v_dot_h);
        let specular = f * distribution_ggx(n_dot_h, alpha) * visibility_smith(n_dot_l, n_dot_v, alpha);
        return ((vec3<f32>(1.0) - f) * diffuse_color / PI + specular) * light * (PI * n_dot_l);
    }
    return diffuse_color * light * n_dot_l;
}

fn hemisphere(direction: vec3<f32>) -> vec3<f32> {
    let up = ambient_up(vec2<f32>(frame.sky_ambient.w, frame.ground_ambient.w));
    let t = clamp(dot(direction, up) * 0.5 + 0.5, 0.0, 1.0);
    return mix(frame.ground_ambient.rgb, frame.sky_ambient.rgb, t);
}

// Distance fog towards the horizon colour, then exposure and a filmic curve (Narkowicz's fit
// of the ACES curve).
// The tone curve: Narkowicz's fit of the ACES filmic curve, or none (clamped) when the scene
// asks for none (frame.horizon.w).

fn finish(rgb: vec3<f32>, world: vec3<f32>) -> vec3<f32> {
    let distance = length(world - frame.eye.xyz);
    let f = clamp((distance - frame.fog.x) * frame.fog.y, 0.0, 1.0);
    let amount = f * f * (3.0 - 2.0 * f) * frame.fog_color.w;
    let fogged = mix(rgb, frame.fog_color.rgb, amount);
    return tone(fogged * frame.eye.w);
}

// SLOT_UV: a slot's texture coordinates: its set (TEXCOORD_0 or _1) through its transform.
fn slot_uv(input: VertexOutput, rows: array<vec4<f32>, 2>, coord_set: f32) -> vec2<f32> {
    let source = vec3<f32>(select(input.uv, input.uv1, coord_set > 0.5), 1.0);
    return vec2<f32>(dot(rows[0].xyz, source), dot(rows[1].xyz, source));
}

fn uv_base(input: VertexOutput) -> vec2<f32> {
    if (SLOT_UV) {
        return slot_uv(input, array<vec4<f32>, 2>(material.uv_row0, material.uv_row1), material.sets.x);
    }
    return input.uv;
}

fn uv_slot(input: VertexOutput, rows: array<vec4<f32>, 2>, coord_set: f32) -> vec2<f32> {
    if (SLOT_UV) {
        return slot_uv(input, rows, coord_set);
    }
    return input.uv;
}

@fragment
fn fs_main(input: VertexOutput, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    if (DITHER && !dither_keeps(input.flags >> 1u, input.clip.xy)) {
        discard;
    }
    let uv_b = uv_base(input);
    let uv_n = uv_slot(input, material.normal_rows, material.sets.z);
    let base_sample = textureSample(base_texture, material_sampler, uv_b);
    var base = material.base_color * input.color * base_sample;
    if (MASK) {
        if (A2C) {
            // Alpha to coverage: a crisp edge one pixel wide (the alpha sharpened around the
            // cutoff by its screen-space rate of change).
            base.a = clamp((base.a - material.emissive.w) / max(fwidth(base.a), 0.0001) + 0.5, 0.0, 1.0);
        } else {
            if (!PREPASSED && base.a < material.emissive.w) {
                discard;
            }
            base.a = 1.0;
        }
    } else if (!BLEND) {
        base.a = 1.0;
    }
    base = vec4<f32>(base.rgb * input.tint.rgb, base.a * input.tint.a);

    if (UNLIT) {
        return vec4<f32>(finish(base.rgb + input.highlight.rgb, input.world), base.a);
    }

    var n = normalize(input.normal);
    if (DOUBLE_SIDED) {
        n = select(-n, n, front_facing);
    }
    if (NORMAL_MAP) {
        if (frame.sun_color.w > 0.5) {
            let supplied = input.tangent.xyz;
            var t: vec3<f32>;
            var b: vec3<f32>;
            if (dot(supplied, supplied) > 1e-12) {
                t = normalize(supplied - n * dot(n, supplied));
                b = cross(n, t) * select(-1.0, 1.0, input.tangent.w >= 0.0);
            } else {
                let dp_dx = dpdx(input.world);
                let dp_dy = dpdy(input.world);
                let duv_dx = dpdx(uv_n);
                let duv_dy = dpdy(uv_n);
                let denominator = duv_dx.x * duv_dy.y - duv_dy.x * duv_dx.y;
                let derived = (duv_dy.y * dp_dx - duv_dx.y * dp_dy) * select(0.0, 1.0 / denominator, abs(denominator) > 1e-12);
                let orthogonal = derived - n * dot(n, derived);
                t = select(vec3<f32>(1.0, 0.0, 0.0), normalize(orthogonal), dot(orthogonal, orthogonal) > 1e-20);
                b = cross(n, t) * select(1.0, -1.0, denominator < 0.0);
            }
            let sample = textureSample(normal_texture, material_sampler, uv_n).xyz * 2.0 - vec3<f32>(1.0);
            let tangent_normal = sample * vec3<f32>(material.params.z, material.params.z, 1.0);
            n = normalize(mat3x3<f32>(t, b, n) * tangent_normal);
        }
    }

    let l = frame.sun_direction.xyz;
    var sun = frame.sun_color.rgb;
    if (SHADOWS) {
        if ((input.flags & 1u) == 0u) {
            sun *= sun_visibility(input.world, normalize(input.normal));
        }
    }
    let n_dot_l = dot(n, l);
    var color: vec3<f32>;
    if (FOLIAGE) {
        // Thin leaves: wrapped diffuse from the front, light shining through from behind, a
        // hemisphere ambient that favours the sky; no specular.
        let front = clamp((n_dot_l + 0.3) / 1.3, 0.0, 1.0);
        let through = clamp(-n_dot_l, 0.0, 1.0) * 0.45;
        let occlusion = mix(0.55, 1.0, input.color.a);
        var local = vec3<f32>(0.0);
        if (LOCAL_LIGHTS) {
            let count = min(u32(lights.count.x), 16u);
            for (var index = 0u; index < count; index = index + 1u) {
                let at = local_light_at(index, input.world);
                let d = dot(n, at.xyz);
                local += lights.lights[index].color.rgb * at.w * (clamp((d + 0.3) / 1.3, 0.0, 1.0) + clamp(-d, 0.0, 1.0) * 0.45) * 0.85;
            }
        }
        var sky_light = hemisphere(n);
        if (IMAGE_LIGHT) {
            sky_light = environment_irradiance(n);
        }
        color = base.rgb * (sun * (front + through) * 0.85 + local + sky_light * occlusion);
    } else {
        let mr = textureSample(metallic_roughness_texture, material_sampler, uv_slot(input, material.mr_rows, material.sets.y));
        let metallic = clamp(material.params.x * mr.b, 0.0, 1.0);
        let roughness = clamp(material.params.y * mr.g, 0.04, 1.0);
        var occlusion = 1.0;
        if (material.flags.x > 0.5) {
            let o = textureSample(occlusion_texture, material_sampler, uv_slot(input, material.occlusion_rows, material.sets.w)).r;
            occlusion = 1.0 + material.params.w * (o - 1.0);
        }
        let diffuse_color = base.rgb * (1.0 - metallic);
        let f0 = mix(vec3<f32>(0.04), base.rgb, metallic);
        let v = normalize(frame.eye.xyz - input.world);
        let n_dot_v = clamp(abs(dot(n, v)), 0.001, 1.0);
        var direct = direct_light(n, v, l, sun, n_dot_v, diffuse_color, f0, roughness);
        if (LOCAL_LIGHTS) {
            let count = min(u32(lights.count.x), 16u);
            for (var index = 0u; index < count; index = index + 1u) {
                let at = local_light_at(index, input.world);
                if (at.w > 0.0) {
                    var visible = 1.0;
                    if (SHADOWS && (input.flags & 1u) == 0u) {
                        let layer = lights.lights[index].extra.y;
                        if (layer >= 0.0) {
                            let distance = length(lights.lights[index].position.xyz - input.world);
                            visible = spot_shadow_light(u32(layer), input.world + normalize(input.normal) * lights.lights[index].extra.z * distance);
                        }
                    }
                    direct += direct_light(n, v, at.xyz, lights.lights[index].color.rgb * at.w * visible, n_dot_v, diffuse_color, f0, roughness);
                }
            }
        }
        var ambient = hemisphere(n) * diffuse_color;
        if (IMAGE_LIGHT) {
            ambient = image_light(n, v, n_dot_v, diffuse_color, f0, roughness, frame.sun_direction.w > 0.5);
        } else if (frame.sun_direction.w > 0.5) {
            let r = reflect(-v, n);
            ambient += hemisphere(r) * environment_brdf_approx(f0, roughness, n_dot_v);
        }
        color = direct + ambient * occlusion;
    }
    let emissive = material.emissive.rgb * textureSample(emissive_texture, material_sampler, uv_slot(input, material.emissive_rows, material.sets1.x)).rgb;
    color += emissive * input.highlight.w + input.highlight.rgb;
    return vec4<f32>(finish(color, input.world), base.a);
}

// The depth pre-pass: depth only (the colour is not written), alpha-tested parts tested.
@fragment
fn fs_depth(input: VertexOutput) -> @location(0) vec4<f32> {
    if (DITHER && !dither_keeps(input.flags >> 1u, input.clip.xy)) {
        discard;
    }
    if (MASK) {
        let a = material.base_color.a * input.color.a * textureSample(base_texture, material_sampler, uv_base(input)).a;
        if (a < material.emissive.w) {
            discard;
        }
    }
    return vec4<f32>(0.0);
}

// The shadow passes: depth only; alpha-tested parts tested (no colour target at all).
@fragment
fn fs_shadow(input: VertexOutput) {
    if (MASK) {
        let a = material.base_color.a * input.color.a * textureSample(base_texture, material_sampler, uv_base(input)).a;
        if (a < material.emissive.w) {
            discard;
        }
    }
}

// --------------------------------------------------------------------------------- the sky

struct SkyOutput {
    @builtin(position) clip: vec4<f32>,
    // The far-plane point of the pixel, homogeneous: linear across the screen, so the
    // per-pixel matrix product is done once per vertex.
    @location(0) far: vec4<f32>,
};

@vertex
fn vs_sky(@builtin(vertex_index) index: u32) -> SkyOutput {
    let xy = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u)) * 2.0 - vec2<f32>(1.0);
    var output: SkyOutput;
    output.clip = vec4<f32>(xy, 1.0, 1.0);
    output.far = frame.inverse_view_proj * vec4<f32>(xy, 1.0, 1.0);
    return output;
}

@fragment
fn fs_sky(input: SkyOutput) -> @location(0) vec4<f32> {
    let direction = normalize(input.far.xyz / input.far.w - frame.eye.xyz);
    let up = clamp(direction.y, 0.0, 1.0);
    var color = mix(frame.horizon.rgb, frame.zenith.rgb, sqrt(up));
    if (frame.zenith.w > 0.5) {
        let sun = max(dot(direction, frame.sun_direction.xyz), 0.0);
        let sun2 = sun * sun;
        let sun4 = sun2 * sun2;
        let sun12 = sun4 * sun4 * sun4;
        color += frame.sun_color.rgb * (pow(sun, 900.0) * 4.0 + sun12 * 0.06);
    }
    return vec4<f32>(tone(color * frame.eye.w), 1.0);
}

// The frame's tone operator (tone.wgsl).
fn tone(x: vec3<f32>) -> vec3<f32> {
    // TONE: 0 the frame's operator (read per pixel), else the pipeline's (number + 1).
    if (TONE == 0u) {
        return tone_operator(x, u32(frame.horizon.w + 0.5));
    }
    return tone_operator(x, TONE - 1u);
}
