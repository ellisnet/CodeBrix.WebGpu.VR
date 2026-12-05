//! The demo's room-scale scene, in real-world metres, rendered once per eye.
//!
//! Application-side rendering. It uses only wgpu API that the wgpu-native C API also
//! offers (render pipelines, WGSL, vertex/index/instance buffers, uniform buffers, depth
//! textures, one render pass per eye, pass timestamp writes), and no multiview: the
//! smallest set an application on the C interface can also use. The repository itself is
//! not limited to it (every capability of wgpu 29.0.3 may be used, and the shipped
//! renderer draws both eyes in one multiview pass where it can; see README.txt).
//!
//! What is in it (world axes: +X east, +Y up, -Z north; the floor is at y = 0 and the
//! viewer's eyes about 1.6 m above it):
//! * a sky gradient with a bright horizon band, and a floor with a thick 1 m grid (5 m
//!   lines thicker still);
//! * at 12 m in each compass direction a large coloured wall with a white block letter:
//!   N red (north, straight ahead at start), E green, S blue, W yellow;
//! * overhead a large magenta cross, and on the floor under the viewer an orange square
//!   with a white arrow pointing north;
//! * pillars at 0.5, 1, 2, 3, 5, 8, 12 and 20 m in different directions, so stereo depth
//!   is easy to see;
//! * small cubes on thin stands at table height (0.75 to 0.95 m) 0.6 to 1.0 m in front of
//!   the origin: leaning moves them against the far walls (parallax);
//! * with position tracking, a status lamp fixed low in view (head-locked): a bar in the
//!   tracker's state colour on a dark frame. The orange square underfoot is the position
//!   origin ("home");
//! * interactive boxes written per frame after the scene's own ([`Scene::set_interaction`]):
//!   the pointing targets and the motion controllers with their rays (see
//!   [`crate::controller_model`]). Boxes whose colour alpha is above 1.5 are drawn as
//!   striped "ghosts" (a controller whose position is not tracked).
//!
//! [`Scene::render_to`] renders the same into any pair of eye textures, for the offscreen
//! self-test.

use codebrix_hmd_display::codebrix_hmd_core::Pose;
use codebrix_hmd_display::codebrix_hmd_core::glam::{Mat3, Mat4, Quat, Vec3, Vec4};
use codebrix_hmd_display::wgpu;
use codebrix_hmd_display::{Eye, Frame};

/// The viewer's eye height above the floor, in metres.
pub const EYE_HEIGHT: f32 = 1.6;

/// What one eye sees from where.
#[derive(Clone, Copy, Debug)]
pub struct EyeView {
    /// World to clip space.
    pub view_proj: Mat4,
    /// Rotation from eye axes to world axes.
    pub eye_to_world: Mat3,
    /// Tangents of the eye image's edges: left, right, up, down.
    pub fov_tangents: [f32; 4],
    /// Eye position in the world.
    pub position: Vec3,
}

const SHADER: &str = r#"
struct View {
    view_proj: mat4x4<f32>,
    eye_to_world: mat3x3<f32>,
    fov: vec4<f32>,
    size: vec4<f32>,
    eye_pos: vec4<f32>,
};
@group(0) @binding(0) var<uniform> view: View;

const LIGHT: vec3<f32> = vec3<f32>(0.37, 0.86, 0.35);
const HORIZON: vec3<f32> = vec3<f32>(0.82, 0.86, 0.93);

fn fog(c: vec3<f32>, world: vec3<f32>) -> vec3<f32> {
    let d = distance(world, view.eye_pos.xyz);
    return mix(c, HORIZON, clamp((d - 30.0) / 120.0, 0.0, 0.75));
}

struct BoxOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) colour: vec4<f32>,
    @location(2) world: vec3<f32>,
};

@vertex
fn vs_box(
    @location(0) p: vec3<f32>,
    @location(1) n: vec3<f32>,
    @location(2) m0: vec4<f32>,
    @location(3) m1: vec4<f32>,
    @location(4) m2: vec4<f32>,
    @location(5) m3: vec4<f32>,
    @location(6) colour: vec4<f32>,
) -> BoxOut {
    let model = mat4x4<f32>(m0, m1, m2, m3);
    let world = model * vec4<f32>(p, 1.0);
    var o: BoxOut;
    o.pos = view.view_proj * world;
    o.normal = normalize((model * vec4<f32>(n, 0.0)).xyz);
    o.colour = colour;
    o.world = world.xyz;
    return o;
}

@fragment
fn fs_box(i: BoxOut) -> @location(0) vec4<f32> {
    var lit = i.colour.a;
    // Alpha above 3.5 marks a see-through box (a parked controller's camera ghost, see
    // `see_through`; the same screen-door as codebrix-hmd-runtime's boxes): only the pixels
    // of a 4 x 4 ordered dither below the coverage are drawn (at most 40 %), lit.
    if (lit > 3.5) {
        let coverage = clamp(lit - 4.0, 0.0, 1.0) * 0.4;
        let px = u32(i.pos.x) % 4u;
        let py = u32(i.pos.y) % 4u;
        var bayer = array<f32, 16>(0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0, 3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0, 5.0);
        if ((bayer[py * 4u + px] + 0.5) / 16.0 >= coverage) {
            discard;
        }
        lit = 1.0;
    }
    // Alpha above 1.5 marks a "ghost" (a controller whose position is not tracked):
    // diagonal stripes are left out, half of every 2 cm along each world axis (the
    // stripes run across the direction (1, 1, -1); measured across them the period is
    // 2 / sqrt(3) = 1.15 cm).
    else if (lit > 1.5) {
        if (fract((i.world.x + i.world.y - i.world.z) * 50.0) < 0.5) {
            discard;
        }
        lit = lit - 2.0;
    }
    let diffuse = max(dot(normalize(i.normal), LIGHT), 0.0);
    // Faces turned away from the light keep a tint of their own so edges stay visible.
    // Alpha says how much the box is lit: markers (alpha 0) show their full colour.
    let shade = mix(1.0, 0.32 + 0.68 * diffuse + 0.08 * i.normal.x, lit);
    return vec4<f32>(fog(i.colour.rgb * shade, i.world), 1.0);
}

struct FloorOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) world: vec3<f32>,
};

@vertex
fn vs_floor(@location(0) p: vec3<f32>) -> FloorOut {
    var o: FloorOut;
    o.pos = view.view_proj * vec4<f32>(p, 1.0);
    o.world = p;
    return o;
}

// Coverage of grid lines `width` metres wide every `spacing` metres, anti-aliased.
fn grid(coord: vec2<f32>, spacing: f32, width: f32, fw: vec2<f32>) -> f32 {
    let d = abs(fract(coord / spacing - 0.5) - 0.5) * spacing;
    let a = vec2<f32>(1.0) - smoothstep(vec2<f32>(width * 0.5) - fw, vec2<f32>(width * 0.5) + fw, d);
    // Lines thinner than a pixel fade instead of shimmering.
    let fade = clamp(vec2<f32>(width) / (fw * 1.5), vec2<f32>(0.0), vec2<f32>(1.0));
    return max(a.x * fade.x, a.y * fade.y);
}

@fragment
fn fs_floor(i: FloorOut) -> @location(0) vec4<f32> {
    let xz = i.world.xz;
    let fw = fwidth(xz);
    var c = vec3<f32>(0.16, 0.17, 0.19);
    c = mix(c, vec3<f32>(0.62, 0.64, 0.68), grid(xz, 1.0, 0.05, fw));
    c = mix(c, vec3<f32>(0.95, 0.95, 0.9), grid(xz, 5.0, 0.14, fw));
    return vec4<f32>(fog(c, i.world), 1.0);
}

@vertex
fn vs_sky(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let q = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    // At the far plane: drawn last, only where nothing else is.
    return vec4<f32>(q.x * 2.0 - 1.0, 1.0 - q.y * 2.0, 1.0, 1.0);
}

@fragment
fn fs_sky(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = pos.xy / view.size.xy;
    let t = vec2<f32>(mix(view.fov.x, view.fov.y, uv.x), mix(view.fov.z, view.fov.w, uv.y));
    let dir = normalize(view.eye_to_world * vec3<f32>(t, -1.0));
    let e = dir.y;
    var c: vec3<f32>;
    if (e >= 0.0) {
        c = mix(HORIZON, vec3<f32>(0.42, 0.6, 0.9), smoothstep(0.0, 0.25, e));
        c = mix(c, vec3<f32>(0.08, 0.18, 0.5), smoothstep(0.25, 1.0, e));
    } else {
        c = mix(vec3<f32>(0.3, 0.27, 0.24), vec3<f32>(0.08, 0.07, 0.06), smoothstep(0.0, 0.4, -e));
    }
    // A warm band along the horizon.
    c = mix(c, vec3<f32>(1.0, 0.72, 0.4), 0.8 * (1.0 - smoothstep(0.0, 0.035, abs(e))));
    return vec4<f32>(c, 1.0);
}
"#;

/// One box instance: model matrix (unit cube to world) and colour. The colour's alpha
/// says how much the box is lit (0: its full colour, unlit); 2 is added for a striped
/// "ghost" ([`ghost`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Instance {
    /// Unit cube (centred on the origin, edge 1) to world.
    pub model: Mat4,
    /// Colour and lighting amount.
    pub colour: Vec4,
}

impl Instance {
    /// An instance that covers no pixels.
    pub const NONE: Instance = Instance { model: Mat4::ZERO, colour: Vec4::ZERO };
}

/// A box with its centre at `center` and extents `size` along the axes `x`, `y`, `z`.
pub fn oriented_box(center: Vec3, x: Vec3, y: Vec3, z: Vec3, size: Vec3, colour: [f32; 3]) -> Instance {
    Instance {
        model: Mat4::from_cols(
            (x * size.x).extend(0.0),
            (y * size.y).extend(0.0),
            (z * size.z).extend(0.0),
            center.extend(1.0),
        ),
        colour: Vec4::new(colour[0], colour[1], colour[2], 1.0),
    }
}

fn axis_box(center: Vec3, size: Vec3, colour: [f32; 3]) -> Instance {
    oriented_box(center, Vec3::X, Vec3::Y, Vec3::Z, size, colour)
}

/// Block letters on a 3 x 5 grid: bars as (x0, y0, x1, y1) in grid units, origin at the
/// bottom left, plus diagonals as (x0, y0, x1, y1) line segments.
fn letter_strokes(letter: char) -> (f32, &'static [[f32; 4]], &'static [[f32; 4]]) {
    match letter {
        'N' => (3.0, &[[0.0, 0.0, 1.0, 5.0], [2.0, 0.0, 3.0, 5.0]], &[[0.5, 4.6, 2.5, 0.4]]),
        'E' => (3.0, &[[0.0, 0.0, 1.0, 5.0], [0.0, 4.0, 3.0, 5.0], [0.0, 2.0, 2.4, 3.0], [0.0, 0.0, 3.0, 1.0]], &[]),
        'S' => (
            3.0,
            &[[0.0, 4.0, 3.0, 5.0], [0.0, 2.0, 3.0, 3.0], [0.0, 0.0, 3.0, 1.0], [0.0, 2.0, 1.0, 5.0], [2.0, 0.0, 3.0, 3.0]],
            &[],
        ),
        'W' => (5.0, &[[0.0, 0.0, 1.0, 5.0], [2.0, 0.0, 3.0, 3.2], [4.0, 0.0, 5.0, 5.0], [0.0, 0.0, 5.0, 1.0]], &[]),
        _ => (0.0, &[], &[]),
    }
}

/// The same box shown in its full colour, without lighting.
pub fn unlit(mut instance: Instance) -> Instance {
    instance.colour.w = 0.0;
    instance
}

/// The same box drawn see-through: a screen-door pattern covering `coverage` (0 to 1) of
/// 40 % of its pixels, lit; for a parked controller's camera ghost (unlike the striped
/// parked picture and the solid active controller).
pub fn see_through(mut instance: Instance, coverage: f32) -> Instance {
    instance.colour.w = 4.0 + coverage.clamp(0.0, 1.0);
    instance
}

/// The same box drawn as a striped "ghost" (diagonal stripes left out).
pub fn ghost(mut instance: Instance) -> Instance {
    if instance.colour.w <= 1.0 {
        instance.colour.w += 2.0;
    }
    instance
}

/// An axis-aligned box in the world, for pointing rays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    /// Lowest corner.
    pub min: Vec3,
    /// Highest corner.
    pub max: Vec3,
}

impl Aabb {
    /// The box around an instance's (rotated) cube.
    pub fn around(instance: &Instance) -> Self {
        let m = instance.model;
        let half = (m.x_axis.truncate().abs() + m.y_axis.truncate().abs() + m.z_axis.truncate().abs()) * 0.5;
        let c = m.w_axis.truncate();
        Self { min: c - half, max: c + half }
    }

    /// Where a ray from `origin` along the unit vector `dir` enters the box: distance and
    /// the face's outward normal; `None` if it misses or starts inside.
    pub fn hit(&self, origin: Vec3, dir: Vec3) -> Option<(f32, Vec3)> {
        let mut near = f32::NEG_INFINITY;
        let mut far = f32::INFINITY;
        let mut normal = Vec3::ZERO;
        for axis in 0..3 {
            let (o, d, lo, hi) = (origin[axis], dir[axis], self.min[axis], self.max[axis]);
            if d.abs() < 1e-9 {
                if o < lo || o > hi {
                    return None;
                }
                continue;
            }
            let (t0, t1) = ((lo - o) / d, (hi - o) / d);
            let (t_in, t_out) = if t0 < t1 { (t0, t1) } else { (t1, t0) };
            if t_in > near {
                near = t_in;
                normal = Vec3::ZERO;
                normal[axis] = -d.signum();
            }
            far = far.min(t_out);
        }
        (near <= far && near > 0.0).then_some((near, normal))
    }
}

/// Boxes a pointing ray can hit: every box of the scene (the floor is a plane at y = 0).
pub fn colliders() -> Vec<Aabb> {
    instances().iter().map(Aabb::around).collect()
}

/// The scene's boxes.
fn instances() -> Vec<Instance> {
    let mut out = Vec::new();
    let white = [0.97, 0.97, 0.95];
    // Compass walls at 12 m with letters.
    let compass = [
        ('N', Vec3::NEG_Z, [0.85, 0.1, 0.08]),
        ('E', Vec3::X, [0.1, 0.7, 0.15]),
        ('S', Vec3::Z, [0.1, 0.3, 0.95]),
        ('W', Vec3::NEG_X, [0.95, 0.8, 0.05]),
    ];
    for (letter, dir, colour) in compass {
        let right = dir.cross(Vec3::Y).normalize();
        let wall_center = dir * 12.0 + Vec3::Y * 2.2;
        out.push(unlit(oriented_box(wall_center, right, Vec3::Y, dir, Vec3::new(4.0, 4.0, 0.3), colour)));
        // The letter, 3 x 5 grid units of 0.6 m, standing 0.1 m in front of the wall.
        let unit = 0.6;
        let (width, bars, diagonals) = letter_strokes(letter);
        let origin = wall_center - right * (0.5 * width * unit) - Vec3::Y * 2.5 * unit - dir * 0.2;
        for b in bars {
            let c = origin + right * ((b[0] + b[2]) * 0.5 * unit) + Vec3::Y * ((b[1] + b[3]) * 0.5 * unit);
            let size = Vec3::new((b[2] - b[0]) * unit, (b[3] - b[1]) * unit, 0.1);
            out.push(unlit(oriented_box(c, right, Vec3::Y, dir, size, white)));
        }
        for d in diagonals {
            let a = origin + right * (d[0] * unit) + Vec3::Y * (d[1] * unit);
            let b = origin + right * (d[2] * unit) + Vec3::Y * (d[3] * unit);
            let along = (b - a).normalize();
            let across = dir.cross(along).normalize();
            let size = Vec3::new((b - a).length() + 0.3 * unit, 0.9 * unit, 0.1);
            out.push(unlit(oriented_box((a + b) * 0.5, along, across, dir, size, white)));
        }
    }
    // Overhead: a magenta cross 10 m up.
    let magenta = [0.9, 0.1, 0.85];
    out.push(unlit(axis_box(Vec3::new(0.0, 10.0, 0.0), Vec3::new(7.0, 0.4, 1.2), magenta)));
    out.push(unlit(axis_box(Vec3::new(0.0, 10.0, 0.0), Vec3::new(1.2, 0.4, 7.0), magenta)));
    // Underfoot: an orange square with a white arrow pointing north.
    out.push(unlit(axis_box(Vec3::new(0.0, 0.01, 0.0), Vec3::new(1.4, 0.02, 1.4), [1.0, 0.45, 0.05])));
    out.push(unlit(axis_box(Vec3::new(0.0, 0.025, 0.1), Vec3::new(0.2, 0.02, 0.8), white)));
    let head = Vec3::new(0.0, 0.025, -0.35);
    for side in [-1.0f32, 1.0] {
        let along = Vec3::new(side * 0.6, 0.0, 0.8).normalize();
        out.push(unlit(oriented_box(head + along * 0.18, along, Vec3::Y, along.cross(Vec3::Y), Vec3::new(0.45, 0.02, 0.16), white)));
    }
    // Pillars at different distances (metres, bearing in degrees clockwise from north).
    let pillars: [(f32, f32, [f32; 3]); 8] = [
        (0.5, 35.0, [0.95, 0.55, 0.1]),
        (1.0, -30.0, [0.2, 0.8, 0.9]),
        (2.0, 15.0, [0.9, 0.25, 0.5]),
        (3.0, -60.0, [0.55, 0.85, 0.2]),
        (5.0, 60.0, [0.95, 0.9, 0.3]),
        (8.0, -15.0, [0.6, 0.35, 0.95]),
        (12.0, 30.0, [0.3, 0.55, 1.0]),
        (20.0, -40.0, [1.0, 0.4, 0.3]),
    ];
    for (distance, bearing, colour) in pillars {
        let b = bearing.to_radians();
        let at = Vec3::new(b.sin(), 0.0, -b.cos()) * distance;
        // Near pillars are thin and only reach chest height so they do not block the view.
        let (width, height) = if distance < 1.5 { (0.08, 1.2) } else { (0.3 + 0.02 * distance, 3.0) };
        out.push(axis_box(at + Vec3::Y * (height * 0.5), Vec3::new(width, height, width), colour));
        // A white cap marks the top.
        out.push(axis_box(at + Vec3::Y * (height + 0.05), Vec3::new(width * 1.4, 0.1, width * 1.4), white));
    }
    // Small cubes at table height near the origin, each on a thin dark stand.
    for (at, size, colour) in TABLE_CUBES {
        out.push(axis_box(at, Vec3::splat(size), colour));
        out.push(axis_box(Vec3::new(at.x, (at.y - size * 0.5) * 0.5, at.z), Vec3::new(0.025, at.y - size * 0.5, 0.025), [0.25, 0.25, 0.28]));
    }
    out
}

/// Cubes at table height near the origin: centre, edge length (metres), colour.
const TABLE_CUBES: [(Vec3, f32, [f32; 3]); 4] = [
    (Vec3::new(0.0, 0.85, -0.6), 0.12, [0.95, 0.95, 0.95]),
    (Vec3::new(-0.3, 0.75, -0.75), 0.1, [1.0, 0.2, 0.2]),
    (Vec3::new(0.42, 0.95, -0.9), 0.1, [0.2, 0.5, 1.0]),
    (Vec3::new(0.15, 0.8, -0.95), 0.08, [1.0, 0.85, 0.1]),
];

/// Instances reserved at the end of the instance buffer for the status lamp: the frame
/// behind it, the lamp.
const LAMP_SLOTS: usize = 2;

/// Instances reserved after the lamp for the interactive boxes (pointing targets and both
/// controllers with their rays).
pub const INTERACTION_SLOTS: usize = 192;

/// The status lamp in head coordinates: centre, size, both rotated so the bar faces the
/// eyes. About 28 degrees below straight ahead, 1.3 m away, half a metre wide.
const LAMP_CENTER: Vec3 = Vec3::new(0.0, -0.62, -1.15);
const LAMP_SIZE: Vec3 = Vec3::new(0.5, 0.09, 0.01);

/// The lamp's instances for a head pose and colour (`None`: nothing drawn).
fn lamp_instances(head: &Pose, colour: Option<[f32; 3]>) -> [Instance; LAMP_SLOTS] {
    let Some(colour) = colour else {
        // A zero-sized box covers no pixels.
        return [0, 1].map(|_| Instance { model: Mat4::ZERO, colour: Vec4::ZERO });
    };
    // Turned about X so the bar's face looks back at the eyes.
    let tilt = Quat::from_rotation_x(LAMP_CENTER.y.atan2(-LAMP_CENTER.z));
    let local = |center: Vec3, size: Vec3, colour: [f32; 3]| {
        let model = Mat4::from_rotation_translation(head.orientation, head.position)
            * Mat4::from_scale_rotation_translation(size, tilt, center);
        unlit(Instance { model, colour: Vec4::new(colour[0], colour[1], colour[2], 1.0) })
    };
    [
        local(LAMP_CENTER + Vec3::new(0.0, 0.0, -0.01), LAMP_SIZE + Vec3::new(0.06, 0.05, 0.0), [0.03, 0.03, 0.03]),
        local(LAMP_CENTER, LAMP_SIZE, colour),
    ]
}

fn instance_floats(list: &[Instance]) -> Vec<f32> {
    list.iter().flat_map(|i| i.model.to_cols_array().into_iter().chain(i.colour.to_array())).collect()
}

/// Unit cube: 24 vertices (position, normal) and 36 indices.
fn cube() -> (Vec<f32>, Vec<u16>) {
    let faces = [
        (Vec3::X, Vec3::Y, Vec3::Z),
        (Vec3::NEG_X, Vec3::Y, Vec3::NEG_Z),
        (Vec3::Y, Vec3::Z, Vec3::X),
        (Vec3::NEG_Y, Vec3::NEG_Z, Vec3::X),
        (Vec3::Z, Vec3::Y, Vec3::NEG_X),
        (Vec3::NEG_Z, Vec3::Y, Vec3::X),
    ];
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for (n, up, right) in faces {
        let base = (vertices.len() / 6) as u16;
        for (s, t) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let p = (n + right * s + up * t) * 0.5;
            vertices.extend_from_slice(&[p.x, p.y, p.z, n.x, n.y, n.z]);
        }
        // Counter-clockwise seen from outside: right x up must point along n.
        if right.cross(up).dot(n) > 0.0 {
            indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        } else {
            indices.extend_from_slice(&[base, base + 2, base + 1, base, base + 3, base + 2]);
        }
    }
    (vertices, indices)
}

fn bytes_of(floats: &[f32]) -> Vec<u8> {
    floats.iter().flat_map(|f| f.to_le_bytes()).collect()
}

fn buffer_with(device: &wgpu::Device, label: &str, bytes: &[u8], usage: wgpu::BufferUsages) -> wgpu::Buffer {
    let mut padded = bytes.to_vec();
    padded.resize(bytes.len().next_multiple_of(4).max(4), 0);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: padded.len() as u64,
        usage,
        mapped_at_creation: true,
    });
    buffer.slice(..).get_mapped_range_mut().copy_from_slice(&padded);
    buffer.unmap();
    buffer
}

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const UNIFORM_FLOATS: usize = 16 + 12 + 4 + 4 + 4;

/// The scene's GPU state.
pub struct Scene {
    box_pipeline: wgpu::RenderPipeline,
    floor_pipeline: wgpu::RenderPipeline,
    sky_pipeline: wgpu::RenderPipeline,
    uniforms: [wgpu::Buffer; 2],
    bind_groups: [wgpu::BindGroup; 2],
    cube_vertices: wgpu::Buffer,
    cube_indices: wgpu::Buffer,
    cube_index_count: u32,
    instances: wgpu::Buffer,
    /// Boxes always drawn: the scene's and the lamp's.
    instance_count: u32,
    lamp_offset: u64,
    lamp: [[f32; 20]; LAMP_SLOTS],
    /// The interactive boxes after the lamp (targets, controllers): as last written.
    interaction: Vec<f32>,
    floor: wgpu::Buffer,
    depth: Option<((u32, u32), wgpu::TextureView)>,
}

impl Scene {
    /// Builds the scene for eye textures of `format`.
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("hmd-demo scene"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("hmd-demo view"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("hmd-demo scene"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let depth = |write: bool, compare| {
            Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(write),
                depth_compare: Some(compare),
                stencil: Default::default(),
                bias: Default::default(),
            })
        };
        let pipeline = |label: &str,
                        vs: &str,
                        fs: &str,
                        buffers: &[wgpu::VertexBufferLayout],
                        depth_stencil: Option<wgpu::DepthStencilState>,
                        cull: Option<wgpu::Face>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers,
                },
                primitive: wgpu::PrimitiveState { cull_mode: cull, ..Default::default() },
                depth_stencil,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(format.into())],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let cube_attributes = [
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 0, shader_location: 0 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 12, shader_location: 1 },
        ];
        let instance_attributes = [
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 0, shader_location: 2 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 16, shader_location: 3 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 32, shader_location: 4 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 48, shader_location: 5 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 64, shader_location: 6 },
        ];
        let box_buffers = [
            wgpu::VertexBufferLayout { array_stride: 24, step_mode: wgpu::VertexStepMode::Vertex, attributes: &cube_attributes },
            wgpu::VertexBufferLayout {
                array_stride: 80,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &instance_attributes,
            },
        ];
        let floor_attributes =
            [wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 0, shader_location: 0 }];
        let floor_buffers =
            [wgpu::VertexBufferLayout { array_stride: 12, step_mode: wgpu::VertexStepMode::Vertex, attributes: &floor_attributes }];
        let box_pipeline = pipeline(
            "hmd-demo boxes",
            "vs_box",
            "fs_box",
            &box_buffers,
            depth(true, wgpu::CompareFunction::Less),
            Some(wgpu::Face::Back),
        );
        let floor_pipeline =
            pipeline("hmd-demo floor", "vs_floor", "fs_floor", &floor_buffers, depth(true, wgpu::CompareFunction::Less), None);
        let sky_pipeline =
            pipeline("hmd-demo sky", "vs_sky", "fs_sky", &[], depth(false, wgpu::CompareFunction::LessEqual), None);

        let uniforms = [0, 1].map(|_| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("hmd-demo view"),
                size: (UNIFORM_FLOATS * 4) as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        let bind_groups = [0, 1].map(|i| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("hmd-demo view"),
                layout: &layout,
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniforms[i].as_entire_binding() }],
            })
        });
        let (cube_v, cube_i) = cube();
        let cube_index_bytes: Vec<u8> = cube_i.iter().flat_map(|i| i.to_le_bytes()).collect();
        let mut instance_list = instances();
        let lamp_offset = (instance_list.len() * 80) as u64;
        instance_list.extend(lamp_instances(&Pose::new(Quat::IDENTITY, Vec3::ZERO), None));
        let instance_count = instance_list.len() as u32;
        // Room for the interactive boxes, written each frame they change.
        instance_list.extend(std::iter::repeat_n(Instance::NONE, INTERACTION_SLOTS));
        let instance_floats = instance_floats(&instance_list);
        let r = 150.0f32;
        let floor_floats = [-r, 0.0, -r, -r, 0.0, r, r, 0.0, r, -r, 0.0, -r, r, 0.0, r, r, 0.0, -r];
        Self {
            box_pipeline,
            floor_pipeline,
            sky_pipeline,
            bind_groups,
            uniforms,
            cube_vertices: buffer_with(device, "hmd-demo cube", &bytes_of(&cube_v), wgpu::BufferUsages::VERTEX),
            cube_indices: buffer_with(device, "hmd-demo cube indices", &cube_index_bytes, wgpu::BufferUsages::INDEX),
            cube_index_count: cube_i.len() as u32,
            instances: buffer_with(
                device,
                "hmd-demo instances",
                &bytes_of(&instance_floats),
                wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            ),
            instance_count,
            lamp_offset,
            lamp: [[0.0; 20]; LAMP_SLOTS],
            interaction: Vec::new(),
            floor: buffer_with(device, "hmd-demo floor", &bytes_of(&floor_floats), wgpu::BufferUsages::VERTEX),
            depth: None,
        }
    }

    /// Places the status lamp low in view for the head pose the frame is rendered with
    /// (`None`: no lamp). Writes the lamp's instances only when they change.
    pub fn set_status_lamp(&mut self, queue: &wgpu::Queue, head: &Pose, colour: Option<[f32; 3]>) {
        let floats = instance_floats(&lamp_instances(head, colour));
        let mut lamp = [[0.0f32; 20]; LAMP_SLOTS];
        for (slot, chunk) in lamp.iter_mut().zip(floats.chunks(20)) {
            slot.copy_from_slice(chunk);
        }
        if lamp != self.lamp {
            self.lamp = lamp;
            queue.write_buffer(&self.instances, self.lamp_offset, &bytes_of(&floats));
        }
    }

    /// Sets the interactive boxes drawn after the scene (pointing targets, controllers; at
    /// most [`INTERACTION_SLOTS`], the rest is left out). Writes them only when they
    /// change; an empty list draws nothing extra.
    pub fn set_interaction(&mut self, queue: &wgpu::Queue, list: &[Instance]) {
        let floats = instance_floats(&list[..list.len().min(INTERACTION_SLOTS)]);
        if floats != self.interaction {
            if !floats.is_empty() {
                queue.write_buffer(&self.instances, u64::from(self.instance_count) * 80, &bytes_of(&floats));
            }
            self.interaction = floats;
        }
    }

    /// Records both eyes' rendering into the frame's eye textures.
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: &Frame,
        views: &[EyeView; 2],
    ) -> wgpu::CommandBuffer {
        let targets = [frame.eye_view(Eye::Left), frame.eye_view(Eye::Right)];
        self.render_to(device, queue, frame.eye_size(), targets, views, |eye| {
            frame.app_timestamp_writes(eye == Eye::Left, eye == Eye::Right)
        })
    }

    /// Records both eyes' rendering into `targets` (left, right; each `size`, in the
    /// format the scene was built for), with the timestamp writes `timestamps` gives
    /// for each eye's pass. The same rendering as [`render`](Self::render), for an
    /// offscreen check of the scene without the headset.
    pub fn render_to<'t>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        size: (u32, u32),
        targets: [&wgpu::TextureView; 2],
        views: &[EyeView; 2],
        timestamps: impl Fn(Eye) -> Option<wgpu::RenderPassTimestampWrites<'t>>,
    ) -> wgpu::CommandBuffer {
        if self.depth.as_ref().is_none_or(|(s, _)| *s != size) {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("hmd-demo depth"),
                size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: DEPTH_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            self.depth = Some((size, texture.create_view(&Default::default())));
        }
        for (i, view) in views.iter().enumerate() {
            let mut u = [0.0f32; UNIFORM_FLOATS];
            u[0..16].copy_from_slice(&view.view_proj.to_cols_array());
            for (c, col) in [view.eye_to_world.x_axis, view.eye_to_world.y_axis, view.eye_to_world.z_axis]
                .into_iter()
                .enumerate()
            {
                u[16 + c * 4..16 + c * 4 + 3].copy_from_slice(&col.to_array());
            }
            u[28..32].copy_from_slice(&view.fov_tangents);
            u[32..36].copy_from_slice(&[size.0 as f32, size.1 as f32, 0.0, 0.0]);
            u[36..40].copy_from_slice(&view.position.extend(1.0).to_array());
            queue.write_buffer(&self.uniforms[i], 0, &bytes_of(&u));
        }
        let depth = &self.depth.as_ref().expect("created above").1;
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("hmd-demo scene") });
        for eye in Eye::BOTH {
            let i = eye.layer() as usize;
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(match eye {
                    Eye::Left => "hmd-demo left eye",
                    Eye::Right => "hmd-demo right eye",
                }),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: targets[i],
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
                    stencil_ops: None,
                }),
                timestamp_writes: timestamps(eye),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.bind_groups[i], &[]);
            pass.set_pipeline(&self.box_pipeline);
            pass.set_vertex_buffer(0, self.cube_vertices.slice(..));
            pass.set_vertex_buffer(1, self.instances.slice(..));
            pass.set_index_buffer(self.cube_indices.slice(..), wgpu::IndexFormat::Uint16);
            let interactive = (self.interaction.len() / 20) as u32;
            pass.draw_indexed(0..self.cube_index_count, 0, 0..self.instance_count + interactive);
            pass.set_pipeline(&self.floor_pipeline);
            pass.set_vertex_buffer(0, self.floor.slice(..));
            pass.draw(0..6, 0..1);
            pass.set_pipeline(&self.sky_pipeline);
            pass.draw(0..3, 0..1);
        }
        encoder.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cube_faces_wind_counter_clockwise_from_outside() {
        let (v, i) = cube();
        for tri in i.chunks(3) {
            let p = |k: u16| Vec3::new(v[k as usize * 6], v[k as usize * 6 + 1], v[k as usize * 6 + 2]);
            let n = Vec3::new(v[tri[0] as usize * 6 + 3], v[tri[0] as usize * 6 + 4], v[tri[0] as usize * 6 + 5]);
            let face = (p(tri[1]) - p(tri[0])).cross(p(tri[2]) - p(tri[0]));
            assert!(face.dot(n) > 0.0);
        }
    }

    #[test]
    fn the_lamp_sits_low_in_view_and_follows_the_head() {
        let head = Pose::new(Quat::from_rotation_y(1.0), Vec3::new(0.3, 1.6, -0.2));
        let [frame, lamp] = lamp_instances(&head, Some([0.0, 1.0, 0.0]));
        let centre = lamp.model.w_axis.truncate();
        // In head coordinates the lamp's centre is where it was put.
        let local = head.orientation.inverse() * (centre - head.position);
        assert!((local - LAMP_CENTER).length() < 1e-5, "{local}");
        let below = (-local.y).atan2(-local.z).to_degrees();
        assert!((20.0..35.0).contains(&below), "{below}");
        // Its face (+Z) looks back towards the head.
        let face = (head.orientation.inverse() * lamp.model.z_axis.truncate()).normalize();
        assert!(face.dot(-LAMP_CENTER.normalize()) > 0.999, "{face}");
        // The frame is behind the lamp and larger; unlit.
        assert!(frame.model.x_axis.truncate().length() > lamp.model.x_axis.truncate().length());
        assert_eq!(lamp.colour.w, 0.0);
        // No colour: nothing drawn.
        let none = lamp_instances(&head, None);
        assert_eq!(none[1].model, Mat4::ZERO);
    }

    #[test]
    fn table_cubes_are_near_the_origin_at_table_height() {
        for (at, size, _) in TABLE_CUBES {
            let d = Vec3::new(at.x, 0.0, at.z).length();
            assert!((0.5..=1.0).contains(&d), "{d}");
            assert!((0.7..=1.0).contains(&at.y) && size <= 0.15);
        }
    }

    #[test]
    fn compass_walls_lie_in_their_directions() {
        let list = instances();
        // The first wall is north (-Z) at 12 m, the second east (+X).
        assert!((list[0].model.w_axis.truncate() - Vec3::new(0.0, 2.2, -12.0)).length() < 1e-5);
        assert!(list.iter().any(|i| (i.model.w_axis.truncate() - Vec3::new(12.0, 2.2, 0.0)).length() < 1e-5));
    }
}
