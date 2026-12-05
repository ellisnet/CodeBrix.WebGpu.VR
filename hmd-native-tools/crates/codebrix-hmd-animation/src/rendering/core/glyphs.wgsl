// COVERAGE TEXT (Not in C#; glyph_gpu.rs, after common.wgsl): one quad per glyph, its corners on
// whole device pixels, its texels read one to one from a page of the glyph atlas (one byte of
// coverage a texel, textureLoad: no filtering), the mask turned by the glyph's quarter turn. The
// fragment writes LINEAR PREMULTIPLIED colour (blended "over" like every draw of the renderer),
// plain coverage or with the edge correction of coverage_blend.rs - its CPU mirror, which the host tests check
// against a browser's sRGB-value blend: keep the two in step. A quad covering whole pixels has
// full sample coverage in the 4x targets, so every sample gets the same value and the final
// average is that value (no blur).

struct GlyphOut {
    @builtin(position) position: vec4<f32>,
    // The texel the fragment reads (a texel centre at a pixel centre).
    @location(0) texel: vec2<f32>,
    // The text's straight sRGB-encoded colour and alpha.
    @location(1) @interpolate(flat) color: vec4<f32>,
    // The sRGB-encoded background the edges are corrected for.
    @location(2) @interpolate(flat) back: vec3<f32>,
};

@group(1) @binding(0) var glyph_page: texture_2d<f32>;

@vertex
fn vs_glyph(@builtin(vertex_index) index: u32, @location(0) rect: vec4<f32>, @location(1) texel: vec4<f32>, @location(2) color: vec4<f32>, @location(3) back: vec4<f32>) -> GlyphOut {
    // Two triangles: corners 0 1 2 and 0 2 3 (top-left, top-right, bottom-right, bottom-left).
    var corner_of = array<u32, 6>(0u, 1u, 2u, 0u, 2u, 3u);
    var device = array<vec2<f32>, 4>(rect.xy, vec2<f32>(rect.z, rect.y), rect.zw, vec2<f32>(rect.x, rect.w));
    var upright = array<vec2<f32>, 4>(texel.xy, vec2<f32>(texel.z, texel.y), texel.zw, vec2<f32>(texel.x, texel.w));
    let k = corner_of[index];
    // A quarter turn q: device corner k shows upright corner (k - q) mod 4.
    let q = u32(back.w + 0.5) % 4u;
    var out: GlyphOut;
    out.position = to_clip(device[k]);
    out.texel = upright[(k + 4u - q) % 4u];
    out.color = color;
    out.back = back.xyz;
    return out;
}

@fragment
fn fs_glyph(in: GlyphOut) -> @location(0) vec4<f32> {
    let coverage = textureLoad(glyph_page, vec2<i32>(floor(in.texel)), 0).r;
    let a = clamp(coverage * in.color.a, 0.0, 1.0);
    let c = srgb_to_linear(in.color.rgb);
    // A negative red: plain coverage, no correction (CoverageBackground::Page and
    // TextBackdrop::Page; in the browser version, the page through a transparent canvas, whose
    // own sRGB-value compositing made it exact; coverage_blend.rs).
    let plain = vec4<f32>(c * a, a);
    // The browser's blend over the background, in sRGB-encoded values, then linear.
    let back = max(in.back, vec3<f32>(0.0));
    let r = srgb_to_linear(in.color.rgb * a + back * (1.0 - a));
    let b = srgb_to_linear(back);
    let w = vec3<f32>(0.2126, 0.7152, 0.0722);
    let d = dot(c, w) - dot(b, w);
    let steps = min(clamp((dot(r, w) - dot(b, w)) * d / (d * d + 1e-6), 0.0, 1.0), 2.4 * a);
    // Raised where a channel needs it, so that every channel ends exactly as the browser's blend
    // over the background (coverage_blend.rs).
    let low = select(vec3<f32>(0.0), vec3<f32>(1.0) - r / max(b, vec3<f32>(1e-6)), b > vec3<f32>(1e-6));
    let high = select(vec3<f32>(0.0), (r - b) / max(vec3<f32>(1.0) - b, vec3<f32>(1e-6)), b < vec3<f32>(1.0 - 1e-6));
    let need = max(max(low, high), vec3<f32>(0.0));
    let alpha = clamp(max(steps, max(need.x, max(need.y, need.z))), 0.0, 1.0);
    let p = clamp(r - b * (1.0 - alpha), vec3<f32>(0.0), vec3<f32>(alpha));
    let corrected = select(vec4<f32>(p, alpha), plain, in.back.x < 0.0);
    return select(corrected, vec4<f32>(0.0), a <= 0.0);
}
