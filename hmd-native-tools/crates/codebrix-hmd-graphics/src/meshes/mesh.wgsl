// The lit mesh shader: the meshes the application builds itself (MeshData + LitMaterial, placed as
// mesh instances - placeholder boxes, markers, rings). Lighting is the C# LitMaterial's
// Blinn-Phong: one directional light, a hemisphere ambient (the same colour above and below when
// the scene gives no ground colour) and a specular term of the material's shininess and
// strength; then the scene's distance fog. There is NO tone curve: a lit mesh writes its lit
// colour as it is (as the C# mesh renderer and the runtime's box renderer do), into the sRGB eye
// target, which encodes it.
//
// Variant constants put in front of this source: FADED - drawn with the blended pipeline (the
// material is translucent): the alpha is kept; LOCAL_LIGHTS - the frame's local lights add their
// Blinn-Phong terms; SHADOWS - the sun's light and shadowed spotlights' are shadowed. The shared
// shading (render/shading.wgsl: local lights, shadow maps at bindings 3 to 6) is appended.

struct Frame {
    view_proj: mat4x4<f32>,
    // xyz: the eye's position.
    eye: vec4<f32>,
    // xyz: the direction the light TRAVELS (unit); w: unused.
    light_direction: vec4<f32>,
    // rgb: the light's colour times intensity.
    light_color: vec4<f32>,
    sky_ambient: vec4<f32>,
    ground_ambient: vec4<f32>,
    // rgb: the fog colour; w: the most fog.
    fog_color: vec4<f32>,
    // x: fog start; y: 1 / (end - start).
    fog: vec4<f32>,
};

struct Material {
    // Linear RGBA.
    base_color: vec4<f32>,
    // x: shininess; y: specular strength; z: 1 unlit; w: alpha (-1 force opaque, 0 keep, > 0 the
    // mask cutoff).
    params: vec4<f32>,
    // The texture-coordinate transform's two rows: uv' = (row0 . (u, v, 1), row1 . (u, v, 1)).
    uv_row0: vec4<f32>,
    uv_row1: vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: Frame;
@group(1) @binding(0) var<uniform> material: Material;
@group(1) @binding(1) var base_texture: texture_2d<f32>;
@group(1) @binding(2) var base_sampler: sampler;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) color: vec4<f32>,
    // The instance: the world matrix's top three rows.
    @location(4) row0: vec4<f32>,
    @location(5) row1: vec4<f32>,
    @location(6) row2: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) color: vec4<f32>,
};

@vertex
fn vs_main(input: VertexInput) -> VertexOutput {
    let p = vec4<f32>(input.position, 1.0);
    let world = vec3<f32>(dot(input.row0, p), dot(input.row1, p), dot(input.row2, p));
    // The cofactor matrix (the determinant times the inverse transpose) transforms normals under
    // non-uniform scale without an inverse; the determinant's sign is taken out so that a
    // mirrored instance's normals still point out of it (the pipeline flips its winding).
    let basis = transpose(mat3x3<f32>(input.row0.xyz, input.row1.xyz, input.row2.xyz));
    let cofactor = mat3x3<f32>(cross(basis[1], basis[2]), cross(basis[2], basis[0]), cross(basis[0], basis[1])) * sign(determinant(basis));
    var output: VertexOutput;
    output.clip = frame.view_proj * vec4<f32>(world, 1.0);
    output.world = world;
    output.normal = cofactor * input.normal;
    let uv = vec3<f32>(input.uv, 1.0);
    output.uv = vec2<f32>(dot(material.uv_row0.xyz, uv), dot(material.uv_row1.xyz, uv));
    output.color = input.color;
    return output;
}

@fragment
fn fs_main(input: VertexOutput, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    var albedo = material.base_color * input.color * textureSample(base_texture, base_sampler, input.uv);
    if (material.params.w > 0.0) {
        if (albedo.a < material.params.w) {
            discard;
        }
        albedo.a = 1.0;
    } else if (material.params.w < 0.0 || !FADED) {
        albedo.a = 1.0;
    }
    if (material.params.z > 0.5) {
        // Unlit: the colour as it is, without fog (labels and markers stay readable).
        return albedo;
    }
    var n = normalize(input.normal);
    if (!front_facing) {
        n = -n;
    }
    let l = -frame.light_direction.xyz;
    let v = normalize(frame.eye.xyz - input.world);
    let h = normalize(l + v);
    var sun = frame.light_color.rgb;
    if (SHADOWS) {
        sun *= sun_visibility(input.world, n);
    }
    let diffuse = max(dot(n, l), 0.0);
    var specular = 0.0;
    if (diffuse > 0.0) {
        specular = pow(max(dot(n, h), 0.0), material.params.x) * material.params.y;
    }
    let up = ambient_up(vec2<f32>(frame.sky_ambient.w, frame.ground_ambient.w));
    let ambient = mix(frame.ground_ambient.rgb, frame.sky_ambient.rgb, clamp(dot(n, up) * 0.5 + 0.5, 0.0, 1.0));
    var lit = albedo.rgb * (ambient + diffuse * sun) + specular * sun;
    if (LOCAL_LIGHTS) {
        let count = min(u32(lights.count.x), 16u);
        for (var index = 0u; index < count; index = index + 1u) {
            let light = lights.lights[index];
            let to_light = light.position.xyz - input.world;
            let distance = length(to_light);
            let ll = to_light / max(distance, 1e-6);
            var attenuation = local_falloff(distance, light.position.w);
            if (light.color.w > 0.5) {
                attenuation *= local_cone(dot(-ll, light.direction.xyz), light.extra.x, light.direction.w);
            }
            if (SHADOWS && light.extra.y >= 0.0 && attenuation > 0.0) {
                attenuation *= spot_shadow_light(u32(light.extra.y), input.world + n * light.extra.z * distance);
            }
            let d = max(dot(n, ll), 0.0);
            var s = 0.0;
            if (d > 0.0) {
                s = pow(max(dot(n, normalize(ll + v)), 0.0), material.params.x) * material.params.y;
            }
            lit += (albedo.rgb * d + s) * light.color.rgb * attenuation;
        }
    }
    let distance = length(input.world - frame.eye.xyz);
    let f = clamp((distance - frame.fog.x) * frame.fog.y, 0.0, 1.0);
    let fogged = mix(lit, frame.fog_color.rgb, f * f * (3.0 - 2.0 * f) * frame.fog_color.w);
    return vec4<f32>(fogged, albedo.a);
}

// The shadow pipeline: depth only; alpha-tested materials discard below their cutoff.
@fragment
fn fs_shadow(input: VertexOutput) {
    if (material.params.w > 0.0) {
        let a = material.base_color.a * input.color.a * textureSample(base_texture, base_sampler, input.uv).a;
        if (a < material.params.w) {
            discard;
        }
    }
}
