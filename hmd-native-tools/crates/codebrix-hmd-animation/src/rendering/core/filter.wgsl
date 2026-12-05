// ---- filter.wgsl: the SVG filter primitives, one pass per step (rendering/core/filter_runner.rs) ----
//
// A step draws one triangle over the whole raster, cut to its primitive subregion by a scissor;
// each fragment is one raster pixel (its integer coordinates `c`, the top-left corner). Inputs
// are read texel by texel (textureLoad: the pixel arithmetic is the C# library's, which works on
// whole pixels); a read outside the raster is transparent black. Values (earlier results) hold
// premultiplied LINEAR colour; the source and feImage pictures hold premultiplied sRGB-encoded
// bytes. A step working in sRGB (color-interpolation-filters: sRGB) converts what it reads into
// premultiplied sRGB and its result back to linear.

struct Step {
    op: u32,
    // How each input is read: 0 nothing, 1 a value, 2 a picture, 3 a picture's alpha.
    kind0: u32,
    kind1: u32,
    // 1: the primitive works in sRGB.
    srgb: u32,
    pad: vec4<u32>,
    // The subregion, pixels: x0 y0 x1 y1.
    rect: vec4<f32>,
    // The raster's width and height.
    size: vec4<f32>,
    p: array<vec4<f32>, 8>,
    q: array<vec4<u32>, 2>,
}

@group(0) @binding(0) var<uniform> step: Step;
@group(0) @binding(1) var<storage, read> data: array<f32>;
@group(1) @binding(0) var in0: texture_2d<f32>;
@group(1) @binding(1) var in1: texture_2d<f32>;

const OP_COPY: u32 = 0u;
const OP_OFFSET: u32 = 1u;
const OP_FLOOD: u32 = 2u;
const OP_BLUR_X: u32 = 3u;
const OP_BLUR_Y: u32 = 4u;
const OP_COMPOSITE: u32 = 5u;
const OP_BLEND: u32 = 6u;
const OP_COLOR_MATRIX: u32 = 7u;
const OP_COMPONENT_TRANSFER: u32 = 8u;
const OP_MORPH_X: u32 = 9u;
const OP_MORPH_Y: u32 = 10u;
const OP_CONVOLVE: u32 = 11u;
const OP_DISPLACEMENT: u32 = 12u;
const OP_TILE: u32 = 13u;
const OP_TURBULENCE: u32 = 14u;
const OP_LIGHTING: u32 = 15u;
const OP_DROP_SHADOW: u32 = 16u;
const OP_STORE: u32 = 17u;

@vertex
fn vs_filter(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    // One triangle covering the target.
    let x = f32((i << 1u) & 2u);
    let y = f32(i & 2u);
    return vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let low = c / 12.92;
    let high = pow((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(high, low, c <= vec3<f32>(0.04045));
}

fn linear_to_srgb(c: vec3<f32>) -> vec3<f32> {
    let low = c * 12.92;
    let high = 1.055 * pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(high, low, c <= vec3<f32>(0.0031308));
}

fn premul_srgb_to_linear(c: vec4<f32>) -> vec4<f32> {
    if (c.a <= 0.0) {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(srgb_to_linear(c.rgb / c.a) * c.a, c.a);
}

fn premul_linear_to_srgb(c: vec4<f32>) -> vec4<f32> {
    if (c.a <= 0.0) {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(linear_to_srgb(c.rgb / c.a) * c.a, c.a);
}

// A premultiplied colour clamped: alpha to 0..1, colour to 0..alpha.
fn tidy(c: vec4<f32>) -> vec4<f32> {
    let a = clamp(c.a, 0.0, 1.0);
    return vec4<f32>(clamp(c.rgb, vec3<f32>(0.0), vec3<f32>(a)), a);
}

fn unpremul(c: vec4<f32>) -> vec4<f32> {
    if (c.a <= 0.0) {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(c.rgb / c.a, c.a);
}

fn premul(c: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(c.rgb * c.a, c.a);
}

// One texel of an input as premultiplied linear colour (transparent outside the raster).
fn raw_of(t: texture_2d<f32>, kind: u32, c: vec2<i32>) -> vec4<f32> {
    if (kind == 0u) {
        return vec4<f32>(0.0);
    }
    let dims = vec2<i32>(textureDimensions(t));
    if (c.x < 0 || c.y < 0 || c.x >= dims.x || c.y >= dims.y) {
        return vec4<f32>(0.0);
    }
    let v = textureLoad(t, c, 0);
    if (kind == 1u) {
        return v;
    }
    if (kind == 3u) {
        return vec4<f32>(0.0, 0.0, 0.0, v.a);
    }
    return premul_srgb_to_linear(v);
}

// Into the step's working space and back.
fn to_work(c: vec4<f32>) -> vec4<f32> {
    return select(c, premul_linear_to_srgb(c), step.srgb == 1u);
}

fn from_work(c: vec4<f32>) -> vec4<f32> {
    return select(c, premul_srgb_to_linear(c), step.srgb == 1u);
}

fn fetch0(c: vec2<i32>) -> vec4<f32> {
    return to_work(raw_of(in0, step.kind0, c));
}

fn fetch1(c: vec2<i32>) -> vec4<f32> {
    return to_work(raw_of(in1, step.kind1, c));
}

fn mat(k: u32) -> f32 {
    return step.p[k / 4u][k % 4u];
}

// ---- feComposite (Porter-Duff on premultiplied colour; arithmetic clamped) ----
fn composite(a: vec4<f32>, b: vec4<f32>) -> vec4<f32> {
    switch step.q[0].x {
        case 0u: { return a + b * (1.0 - a.a); }
        case 1u: { return a * b.a; }
        case 2u: { return a * (1.0 - b.a); }
        case 3u: { return a * b.a + b * (1.0 - a.a); }
        case 4u: { return a * (1.0 - b.a) + b * (1.0 - a.a); }
        case 5u: { return min(a + b, vec4<f32>(1.0)); }
        default: {
            let k = step.p[0];
            return tidy(k.x * a * b + k.y * a + k.z * b + vec4<f32>(k.w));
        }
    }
}

// ---- feBlend: the blend functions of Compositing and Blending Level 1 (written from its text) ----
fn hard_light(cb: vec3<f32>, cs: vec3<f32>) -> vec3<f32> {
    let m = cb * 2.0 * cs;
    let s2 = 2.0 * cs - vec3<f32>(1.0);
    let s = cb + s2 - cb * s2;
    return select(s, m, cs <= vec3<f32>(0.5));
}

fn dodge(cb: f32, cs: f32) -> f32 {
    if (cb <= 0.0) {
        return 0.0;
    }
    if (cs >= 1.0) {
        return 1.0;
    }
    return min(1.0, cb / (1.0 - cs));
}

fn burn(cb: f32, cs: f32) -> f32 {
    if (cb >= 1.0) {
        return 1.0;
    }
    if (cs <= 0.0) {
        return 0.0;
    }
    return 1.0 - min(1.0, (1.0 - cb) / cs);
}

fn soft(cb: f32, cs: f32) -> f32 {
    if (cs <= 0.5) {
        return cb - (1.0 - 2.0 * cs) * cb * (1.0 - cb);
    }
    var d = sqrt(cb);
    if (cb <= 0.25) {
        d = ((16.0 * cb - 12.0) * cb + 4.0) * cb;
    }
    return cb + (2.0 * cs - 1.0) * (d - cb);
}

fn lum(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.3, 0.59, 0.11));
}

fn clip_color(c: vec3<f32>) -> vec3<f32> {
    let l = lum(c);
    let n = min(c.r, min(c.g, c.b));
    let x = max(c.r, max(c.g, c.b));
    var o = c;
    if (n < 0.0) {
        o = vec3<f32>(l) + (o - vec3<f32>(l)) * l / max(l - n, 1e-9);
    }
    if (x > 1.0) {
        o = vec3<f32>(l) + (o - vec3<f32>(l)) * (1.0 - l) / max(x - l, 1e-9);
    }
    return o;
}

fn set_lum(c: vec3<f32>, l: f32) -> vec3<f32> {
    return clip_color(c + vec3<f32>(l - lum(c)));
}

fn sat(c: vec3<f32>) -> f32 {
    return max(c.r, max(c.g, c.b)) - min(c.r, min(c.g, c.b));
}

fn set_sat(c: vec3<f32>, s: f32) -> vec3<f32> {
    let mx = max(c.r, max(c.g, c.b));
    let mn = min(c.r, min(c.g, c.b));
    if (mx <= mn) {
        return vec3<f32>(0.0);
    }
    return (c - vec3<f32>(mn)) * s / (mx - mn);
}

fn blend_fn(cb: vec3<f32>, cs: vec3<f32>, mode: u32) -> vec3<f32> {
    switch mode {
        case 1u: { return cb * cs; }
        case 2u: { return cb + cs - cb * cs; }
        case 3u: { return hard_light(cs, cb); }
        case 4u: { return min(cb, cs); }
        case 5u: { return max(cb, cs); }
        case 6u: { return vec3<f32>(dodge(cb.r, cs.r), dodge(cb.g, cs.g), dodge(cb.b, cs.b)); }
        case 7u: { return vec3<f32>(burn(cb.r, cs.r), burn(cb.g, cs.g), burn(cb.b, cs.b)); }
        case 8u: { return hard_light(cb, cs); }
        case 9u: { return vec3<f32>(soft(cb.r, cs.r), soft(cb.g, cs.g), soft(cb.b, cs.b)); }
        case 10u: { return abs(cb - cs); }
        case 11u: { return cb + cs - 2.0 * cb * cs; }
        case 12u: { return set_lum(set_sat(cs, sat(cb)), lum(cb)); }
        case 13u: { return set_lum(set_sat(cb, sat(cs)), lum(cb)); }
        case 14u: { return set_lum(cs, lum(cb)); }
        case 15u: { return set_lum(cb, lum(cs)); }
        default: { return cs; }
    }
}

// `a` (in, the source) blended over `b` (in2, the backdrop), premultiplied.
fn blend(a: vec4<f32>, b: vec4<f32>) -> vec4<f32> {
    let cs = unpremul(a).rgb;
    let cb = unpremul(b).rgb;
    let mixed = blend_fn(cb, cs, step.q[0].x);
    let rgb = (1.0 - b.a) * a.rgb + (1.0 - a.a) * b.rgb + a.a * b.a * clamp(mixed, vec3<f32>(0.0), vec3<f32>(1.0));
    return tidy(vec4<f32>(rgb, a.a + b.a - a.a * b.a));
}

// ---- feComponentTransfer ----
fn transfer(v: f32, ch: u32) -> f32 {
    let t = step.q[0][ch];
    let p = step.p[ch];
    switch t {
        case 1u: {
            let off = i32(p.x);
            let n = i32(p.y);
            if (n == 1) {
                return data[off];
            }
            let x = clamp(v, 0.0, 1.0) * f32(n - 1);
            let k = min(i32(floor(x)), n - 2);
            return data[off + k] + (x - f32(k)) * (data[off + k + 1] - data[off + k]);
        }
        case 2u: {
            let off = i32(p.x);
            let n = i32(p.y);
            let k = clamp(i32(floor(clamp(v, 0.0, 1.0) * f32(n))), 0, n - 1);
            return data[off + k];
        }
        case 3u: { return p.x * v + p.y; }
        case 4u: { return p.x * pow(max(v, 0.0), p.y) + p.z; }
        default: { return v; }
    }
}

// ---- feTurbulence: the per-pixel half of the reference code of SVG 1.1 (see the lattice's
// notice in svg/svg_filter.rs `turbulence_lattice`). ----
const PERLIN_N: i32 = 4096;
const BM: i32 = 255;

fn lattice(i: i32) -> i32 {
    return i32(data[step.q[0].w + u32(i)]);
}

fn gradient(k: u32, i: i32, j: u32) -> f32 {
    return data[step.q[0].w + 514u + (k * 514u + u32(i)) * 2u + j];
}

fn s_curve(t: f32) -> f32 {
    return t * t * (3.0 - 2.0 * t);
}

// One octave's noise at `v`; `stitch` = (width, height, wrapX, wrapY) when stitching.
fn noise2(k: u32, v: vec2<f32>, stitching: bool, stitch: vec4<i32>) -> f32 {
    // The integer and fractional parts taken apart before PERLIN_N is added (the same lattice
    // cells, without f32 losing the fraction to the large offset).
    let fl = floor(v);
    var bx0 = i32(fl.x) + PERLIN_N;
    var by0 = i32(fl.y) + PERLIN_N;
    var bx1 = bx0 + 1;
    var by1 = by0 + 1;
    let rx0 = v.x - fl.x;
    let ry0 = v.y - fl.y;
    let rx1 = rx0 - 1.0;
    let ry1 = ry0 - 1.0;
    if (stitching) {
        if (bx0 >= stitch.z) { bx0 -= stitch.x; }
        if (bx1 >= stitch.z) { bx1 -= stitch.x; }
        if (by0 >= stitch.w) { by0 -= stitch.y; }
        if (by1 >= stitch.w) { by1 -= stitch.y; }
    }
    bx0 &= BM;
    bx1 &= BM;
    by0 &= BM;
    by1 &= BM;
    let i = lattice(bx0);
    let j = lattice(bx1);
    let b00 = lattice(i + by0);
    let b10 = lattice(j + by0);
    let b01 = lattice(i + by1);
    let b11 = lattice(j + by1);
    let sx = s_curve(rx0);
    let sy = s_curve(ry0);
    var u = rx0 * gradient(k, b00, 0u) + ry0 * gradient(k, b00, 1u);
    var w = rx1 * gradient(k, b10, 0u) + ry0 * gradient(k, b10, 1u);
    let a = mix(u, w, sx);
    u = rx0 * gradient(k, b01, 0u) + ry1 * gradient(k, b01, 1u);
    w = rx1 * gradient(k, b11, 0u) + ry1 * gradient(k, b11, 1u);
    let b = mix(u, w, sx);
    return mix(a, b, sy);
}

fn turbulence(k: u32, point: vec2<f32>) -> f32 {
    var freq = step.p[0].xy;
    let tile = step.p[1];
    let octaves = step.q[0].x;
    let fractal = step.q[0].y == 1u;
    var stitching = false;
    var stitch = vec4<i32>(0);
    if (step.q[0].z == 1u && tile.z > 0.0 && tile.w > 0.0) {
        // The frequencies adjusted so the tile's borders are continuous.
        if (freq.x != 0.0) {
            let lo = floor(tile.z * freq.x) / tile.z;
            let hi = ceil(tile.z * freq.x) / tile.z;
            freq.x = select(hi, lo, freq.x / lo < hi / freq.x);
        }
        if (freq.y != 0.0) {
            let lo = floor(tile.w * freq.y) / tile.w;
            let hi = ceil(tile.w * freq.y) / tile.w;
            freq.y = select(hi, lo, freq.y / lo < hi / freq.y);
        }
        stitching = true;
        stitch.x = i32(tile.z * freq.x + 0.5);
        stitch.z = i32(tile.x * freq.x + f32(PERLIN_N) + f32(stitch.x));
        stitch.y = i32(tile.w * freq.y + 0.5);
        stitch.w = i32(tile.y * freq.y + f32(PERLIN_N) + f32(stitch.y));
    }
    var sum = 0.0;
    var v = point * freq;
    var ratio = 1.0;
    for (var o = 0u; o < octaves; o++) {
        let n = noise2(k, v, stitching, stitch);
        sum += select(abs(n), n, fractal) / ratio;
        v *= 2.0;
        ratio *= 2.0;
        if (stitching) {
            stitch.x *= 2;
            stitch.z = 2 * stitch.z - PERLIN_N;
            stitch.y *= 2;
            stitch.w = 2 * stitch.w - PERLIN_N;
        }
    }
    if (fractal) {
        sum = (sum + 1.0) / 2.0;
    }
    return clamp(sum, 0.0, 1.0);
}

// ---- feDiffuseLighting, feSpecularLighting: the C# library's DrawingFilterPrimitives.Light ----
// The specification's Sobel kernels [row case * 3 + column case] (0 first, 1 interior, 2 last).
const KX = array<array<f32, 9>, 9>(
    array<f32, 9>(0.0, 0.0, 0.0, 0.0, -2.0, 2.0, 0.0, -1.0, 1.0),
    array<f32, 9>(0.0, 0.0, 0.0, -2.0, 0.0, 2.0, -1.0, 0.0, 1.0),
    array<f32, 9>(0.0, 0.0, 0.0, -2.0, 2.0, 0.0, -1.0, 1.0, 0.0),
    array<f32, 9>(0.0, -1.0, 1.0, 0.0, -2.0, 2.0, 0.0, -1.0, 1.0),
    array<f32, 9>(-1.0, 0.0, 1.0, -2.0, 0.0, 2.0, -1.0, 0.0, 1.0),
    array<f32, 9>(-1.0, 1.0, 0.0, -2.0, 2.0, 0.0, -1.0, 1.0, 0.0),
    array<f32, 9>(0.0, -1.0, 1.0, 0.0, -2.0, 2.0, 0.0, 0.0, 0.0),
    array<f32, 9>(-1.0, 0.0, 1.0, -2.0, 0.0, 2.0, 0.0, 0.0, 0.0),
    array<f32, 9>(-1.0, 1.0, 0.0, -2.0, 2.0, 0.0, 0.0, 0.0, 0.0),
);
const FX = array<f32, 9>(2.0 / 3.0, 1.0 / 3.0, 2.0 / 3.0, 1.0 / 2.0, 1.0 / 4.0, 1.0 / 2.0, 2.0 / 3.0, 1.0 / 3.0, 2.0 / 3.0);
const KY = array<array<f32, 9>, 9>(
    array<f32, 9>(0.0, 0.0, 0.0, 0.0, -2.0, -1.0, 0.0, 2.0, 1.0),
    array<f32, 9>(0.0, 0.0, 0.0, -1.0, -2.0, -1.0, 1.0, 2.0, 1.0),
    array<f32, 9>(0.0, 0.0, 0.0, -1.0, -2.0, 0.0, 1.0, 2.0, 0.0),
    array<f32, 9>(0.0, -2.0, -1.0, 0.0, 0.0, 0.0, 0.0, 2.0, 1.0),
    array<f32, 9>(-1.0, -2.0, -1.0, 0.0, 0.0, 0.0, 1.0, 2.0, 1.0),
    array<f32, 9>(-1.0, -2.0, 0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 0.0),
    array<f32, 9>(0.0, -2.0, -1.0, 0.0, 2.0, 1.0, 0.0, 0.0, 0.0),
    array<f32, 9>(-1.0, -2.0, -1.0, 1.0, 2.0, 1.0, 0.0, 0.0, 0.0),
    array<f32, 9>(-1.0, -2.0, 0.0, 1.0, 2.0, 0.0, 0.0, 0.0, 0.0),
);
const FY = array<f32, 9>(2.0 / 3.0, 1.0 / 2.0, 2.0 / 3.0, 1.0 / 3.0, 1.0 / 4.0, 1.0 / 3.0, 2.0 / 3.0, 1.0 / 2.0, 2.0 / 3.0);

fn edge_case(i: i32, lo: i32, hi: i32) -> i32 {
    if (i == lo) {
        return 0;
    }
    if (i == hi - 1) {
        return 2;
    }
    return 1;
}

fn safe_normalize(v: vec3<f32>) -> vec3<f32> {
    let l = length(v);
    if (!(l > 0.0)) {
        return vec3<f32>(0.0);
    }
    return v / l;
}

fn lighting(c: vec2<i32>) -> vec4<f32> {
    let lo = vec2<i32>(step.rect.xy);
    let hi = vec2<i32>(step.rect.zw);
    let width = hi.x - lo.x;
    let height = hi.y - lo.y;
    let surface = step.p[0].x;
    // The normal, with the edge kernels on the subregion's edges (the image the C# library lights
    // is the input cropped to the subregion).
    var nx = 0.0;
    var ny = 0.0;
    if (width >= 2 || height >= 2) {
        var column = edge_case(c.x, lo.x, hi.x);
        var row = edge_case(c.y, lo.y, hi.y);
        if (width < 2) {
            column = 1;
        }
        if (height < 2) {
            row = 1;
        }
        let kernel = row * 3 + column;
        var kx = KX;
        var ky = KY;
        var fx = FX;
        var fy = FY;
        var sx = 0.0;
        var sy = 0.0;
        for (var j = 0; j < 3; j++) {
            let y = c.y + j - 1;
            if (y < lo.y || y >= hi.y) {
                continue;
            }
            for (var i = 0; i < 3; i++) {
                let x = c.x + i - 1;
                if (x < lo.x || x >= hi.x) {
                    continue;
                }
                let a = fetch0(vec2<i32>(x, y)).a;
                sx += kx[kernel][j * 3 + i] * a;
                sy += ky[kernel][j * 3 + i] * a;
            }
        }
        if (width >= 2) {
            nx = -surface * fx[kernel] * sx;
        }
        if (height >= 2) {
            ny = -surface * fy[kernel] * sy;
        }
    }
    let n = safe_normalize(vec3<f32>(nx, ny, 1.0));
    var l: vec3<f32>;
    var factor = 1.0;
    let kind = step.q[0].y;
    if (kind == 0u) {
        l = step.p[2].xyz;
    } else {
        let z = surface * fetch0(c).a;
        let pos = step.p[2].xyz;
        l = safe_normalize(vec3<f32>(pos.x - f32(c.x), pos.y - f32(c.y), pos.z - z));
        if (kind == 2u) {
            let s = safe_normalize(step.p[3].xyz - pos);
            let minus_ls = -dot(l, s);
            let cone = step.q[0].z == 1u;
            if (!(minus_ls > 0.0) || (cone && minus_ls < step.p[4].x)) {
                factor = 0.0;
            } else {
                factor = pow(minus_ls, step.p[3].w);
                if (cone && minus_ls < step.p[4].y && step.p[4].z > 0.0) {
                    factor *= (minus_ls - step.p[4].x) / step.p[4].z;
                }
            }
        }
    }
    let constant = step.p[0].y;
    var amount: f32;
    let specular = step.q[0].x == 1u;
    if (specular) {
        let h = safe_normalize(vec3<f32>(l.x, l.y, l.z + 1.0));
        let nh = dot(n, h);
        amount = select(0.0, constant * pow(max(nh, 0.0), step.p[0].z), nh > 0.0);
    } else {
        amount = constant * dot(n, l);
    }
    amount *= factor;
    let rgb = clamp(amount * step.p[1].rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    if (specular) {
        // Alpha is the largest channel; premultiplied, the colour is the channels themselves.
        return vec4<f32>(rgb, max(rgb.r, max(rgb.g, rgb.b)));
    }
    return vec4<f32>(rgb, 1.0);
}

@fragment
fn fs_filter(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let c = vec2<i32>(floor(position.xy));
    let lo = vec2<i32>(step.rect.xy);
    let hi = vec2<i32>(step.rect.zw);
    var out = vec4<f32>(0.0);
    switch step.op {
        case 0u: {
            out = fetch0(c);
        }
        case 1u: {
            // Whole pixels (the C# library rounds the offset).
            let d = vec2<i32>(round(step.p[0].xy));
            out = fetch0(c - d);
        }
        case 2u: {
            out = step.p[0];
        }
        case 3u, 4u: {
            let sigma = step.p[0].x;
            let radius = i32(step.q[0].x);
            let stride = max(i32(step.q[0].y), 1);
            let dir = select(vec2<i32>(0, 1), vec2<i32>(1, 0), step.op == OP_BLUR_X);
            var sum = vec4<f32>(0.0);
            var weights = 0.0;
            for (var k = -radius; k <= radius; k += stride) {
                let w = exp(-f32(k * k) / (2.0 * sigma * sigma));
                sum += w * fetch0(c + dir * k);
                weights += w;
            }
            out = sum / max(weights, 1e-9);
        }
        case 5u: {
            out = composite(fetch0(c), fetch1(c));
        }
        case 6u: {
            out = blend(fetch0(c), fetch1(c));
        }
        case 7u: {
            let s = unpremul(fetch0(c));
            var r = vec4<f32>(0.0);
            for (var i = 0u; i < 4u; i++) {
                r[i] = mat(i * 5u) * s.r + mat(i * 5u + 1u) * s.g + mat(i * 5u + 2u) * s.b + mat(i * 5u + 3u) * s.a + mat(i * 5u + 4u);
            }
            out = premul(clamp(r, vec4<f32>(0.0), vec4<f32>(1.0)));
        }
        case 8u: {
            let s = unpremul(fetch0(c));
            let r = vec4<f32>(transfer(s.r, 0u), transfer(s.g, 1u), transfer(s.b, 2u), transfer(s.a, 3u));
            out = premul(clamp(r, vec4<f32>(0.0), vec4<f32>(1.0)));
        }
        case 9u, 10u: {
            // The extreme of each premultiplied channel over the window, clipped to the subregion.
            let radius = i32(step.q[0].x);
            let dilate = step.q[0].y == 1u;
            let dir = select(vec2<i32>(0, 1), vec2<i32>(1, 0), step.op == OP_MORPH_X);
            var e = select(vec4<f32>(1e9), vec4<f32>(-1e9), dilate);
            for (var k = -radius; k <= radius; k++) {
                let p = c + dir * k;
                if (p.x < lo.x || p.y < lo.y || p.x >= hi.x || p.y >= hi.y) {
                    continue;
                }
                let v = fetch0(p);
                e = select(min(e, v), max(e, v), dilate);
            }
            out = e;
        }
        case 11u: {
            let order = vec2<i32>(step.q[0].xy);
            let anchor = vec2<i32>(step.q[0].zw);
            let edge = step.q[1].x;
            let keep_alpha = step.q[1].y == 1u;
            let off = step.q[1].z;
            let size = hi - lo;
            var sum = vec4<f32>(0.0);
            for (var i = 0; i < order.y; i++) {
                var sy = c.y - anchor.y + i;
                if (sy < lo.y || sy >= hi.y) {
                    if (edge == 2u) {
                        continue;
                    }
                    sy = select(lo.y + ((sy - lo.y) % size.y + size.y) % size.y, clamp(sy, lo.y, hi.y - 1), edge == 0u);
                }
                for (var j = 0; j < order.x; j++) {
                    var sx = c.x - anchor.x + j;
                    if (sx < lo.x || sx >= hi.x) {
                        if (edge == 2u) {
                            continue;
                        }
                        sx = select(lo.x + ((sx - lo.x) % size.x + size.x) % size.x, clamp(sx, lo.x, hi.x - 1), edge == 0u);
                    }
                    let w = data[off + u32(i * order.x + j)];
                    var v = fetch0(vec2<i32>(sx, sy));
                    if (keep_alpha) {
                        v = unpremul(v);
                    }
                    sum += v * w;
                }
            }
            let divisor = step.p[0].x;
            let bias = step.p[0].y;
            if (keep_alpha) {
                let a = fetch0(c).a;
                let rgb = clamp(sum.rgb / divisor + vec3<f32>(bias), vec3<f32>(0.0), vec3<f32>(1.0));
                out = vec4<f32>(rgb * a, a);
            } else {
                let a = clamp(sum.a / divisor + bias, 0.0, 1.0);
                out = vec4<f32>(clamp(sum.rgb / divisor + vec3<f32>(bias), vec3<f32>(0.0), vec3<f32>(a)), a);
            }
        }
        case 12u: {
            // The map's chosen channels as straight values move the pixel; the nearest pixel is taken.
            let m = unpremul(fetch1(c));
            let d = vec2<f32>(step.p[0].x * (m[step.q[0].x] - 0.5), step.p[0].y * (m[step.q[0].y] - 0.5));
            let f = floor(vec2<f32>(c) + vec2<f32>(0.5) + d);
            if (f.x >= 0.0 && f.y >= 0.0 && f.x < step.size.x && f.y < step.size.y) {
                out = fetch0(vec2<i32>(f));
            }
        }
        case 13u: {
            let t0 = vec2<i32>(step.p[0].xy);
            let ts = vec2<i32>(step.p[0].zw) - t0;
            if (ts.x > 0 && ts.y > 0) {
                let s = t0 + ((c - t0) % ts + ts) % ts;
                out = fetch0(s);
            }
        }
        case 14u: {
            // Each pixel's top-left corner in user units.
            let m = step.p[2];
            let t = step.p[3];
            let point = vec2<f32>(f32(c.x) * m.x + f32(c.y) * m.z + t.x, f32(c.x) * m.y + f32(c.y) * m.w + t.y);
            let v = vec4<f32>(turbulence(0u, point), turbulence(1u, point), turbulence(2u, point), turbulence(3u, point));
            out = premul(v);
        }
        case 15u: {
            out = lighting(c);
        }
        case 16u: {
            let d = vec2<i32>(round(step.p[0].xy));
            let shadow = step.p[1] * fetch0(c - d).a;
            let src = fetch1(c);
            out = src + shadow * (1.0 - src.a);
        }
        case 17u: {
            // The result into the output picture: premultiplied sRGB-encoded bytes.
            return premul_linear_to_srgb(tidy(raw_of(in0, step.kind0, c)));
        }
        default: {}
    }
    return from_work(tidy(out));
}
