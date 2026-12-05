// The tone operators (models, ground, sky and the skybox; appended to their shaders). The
// operator is frame.horizon.w: 0 clamp (the exposed linear colour clamped to 1), 1 filmic
// (Narkowicz's single-curve ACES fit: the look the models were tuned with), 2 ACES fitted
// (Hill's RRT + ODT fit), 3 Khronos PBR Neutral, 4 Reinhard, 5 none: the HDR path, where the
// colour is written linear (into a half-float target) and the post pass maps it. Each shader
// with a frame block defines `tone(x)` as tone_operator(x, frame.horizon.w).
// aces_fitted, aces_narkowicz and pbr_neutral follow code published by others (Stephen Hill's
// fit from Baking Lab's ACES.hlsl, MIT; Krzysztof Narkowicz's curve, CC0; the Khronos PBR
// Neutral reference, Apache-2.0): hmd-native-tools/THIRD-PARTY-NOTICES.txt section 14.

fn aces_narkowicz(x: vec3<f32>) -> vec3<f32> {
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
}

// Stephen Hill's fit of the ACES RRT + ODT (sRGB primaries in and out).
fn aces_fitted(color: vec3<f32>) -> vec3<f32> {
    let input = mat3x3<f32>(vec3<f32>(0.59719, 0.07600, 0.02840), vec3<f32>(0.35458, 0.90834, 0.13383), vec3<f32>(0.04823, 0.01566, 0.83777));
    let output = mat3x3<f32>(vec3<f32>(1.60475, -0.10208, -0.00327), vec3<f32>(-0.53108, 1.10813, -0.07276), vec3<f32>(-0.07367, -0.00605, 1.07602));
    let v = input * color;
    let a = v * (v + vec3<f32>(0.0245786)) - vec3<f32>(0.000090537);
    let b = v * (0.983729 * v + vec3<f32>(0.4329510)) + vec3<f32>(0.238081);
    return clamp(output * (a / b), vec3<f32>(0.0), vec3<f32>(1.0));
}

// Khronos PBR Neutral: colours up to about 0.8 pass unchanged, highlights compress.
fn pbr_neutral(input: vec3<f32>) -> vec3<f32> {
    let start_compression = 0.8 - 0.04;
    let desaturation = 0.15;
    var color = input;
    let x = min(color.r, min(color.g, color.b));
    let offset = select(0.04, x - 6.25 * x * x, x < 0.08);
    color -= vec3<f32>(offset);
    let peak = max(color.r, max(color.g, color.b));
    if (peak < start_compression) {
        return color;
    }
    let d = 1.0 - start_compression;
    let new_peak = 1.0 - d * d / (peak + d - start_compression);
    color *= new_peak / peak;
    let g = 1.0 - 1.0 / (desaturation * (peak - new_peak) + 1.0);
    return mix(color, vec3<f32>(new_peak), g);
}

// The tone operator `operator` applied to an exposed linear colour.
fn tone_operator(x: vec3<f32>, curve: u32) -> vec3<f32> {
    let c = max(x, vec3<f32>(0.0));
    switch curve {
        case 1u: { return aces_narkowicz(c); }
        case 2u: { return aces_fitted(c); }
        case 3u: { return clamp(pbr_neutral(c), vec3<f32>(0.0), vec3<f32>(1.0)); }
        case 4u: { return c / (vec3<f32>(1.0) + c); }
        case 5u: { return min(c, vec3<f32>(60000.0)); }
        default: { return min(c, vec3<f32>(1.0)); }
    }
}
