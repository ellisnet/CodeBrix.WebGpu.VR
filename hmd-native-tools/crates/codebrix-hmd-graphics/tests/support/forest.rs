//! The forest game's placeholder forest, for the placeholder-world proof: the game's forest
//! generation (its SplitMix64 generator and `Forest::generate`, so a seed gives the game's own
//! forest) and its box shapes and colours, unchanged except that a box is returned as
//! (centre, rotation, size, colour) for the scene's meshes instead of the runtime's box
//! instance. Test-only: the forest game itself is ported to C# (samples/ForestGame).

#![allow(dead_code, clippy::all)]

use codebrix_hmd_core::glam::{Quat, Vec2, Vec3};

/// One box: centre, rotation, size (edge lengths), linear colour.
#[derive(Clone, Copy, Debug)]
pub struct BoxShape {
    pub center: Vec3,
    pub rotation: Quat,
    pub size: Vec3,
    pub colour: [f32; 3],
}

type Instance = BoxShape;

fn rotated_box(center: Vec3, rotation: Quat, size: Vec3, colour: [f32; 3]) -> Instance {
    BoxShape { center, rotation, size, colour }
}

/// SplitMix64.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rng(u64);

impl Rng {
    /// A generator seeded with `seed`.
    pub fn new(seed: u64) -> Self {
        Self(seed ^ 0x6a09_e667_f3bc_c909)
    }

    /// The next 64 random bits.
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A number in 0..1.
    pub fn unit(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }

    /// A number in `lo..hi`.
    pub fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }

    /// A whole number in `0..n` (`n` > 0).
    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }

    /// True with probability `p`.
    pub fn chance(&mut self, p: f32) -> bool {
        self.unit() < p
    }

    /// An independent generator derived from this one (for a sub-system).
    pub fn fork(&mut self) -> Rng {
        Rng(self.next_u64())
    }
}

/// Half the side of the square forest, metres.
pub const FOREST_HALF: f32 = 60.0;
/// The player keeps this far inside the forest's edge, metres.
pub const EDGE_MARGIN: f32 = 3.0;
/// Radius of the start clearing, metres.
pub const START_CLEARING: f32 = 7.0;
/// The player's body radius for collisions, metres.
pub const PLAYER_RADIUS: f32 = 0.25;
/// Half the width of a path, metres.
pub const PATH_HALF_WIDTH: f32 = 1.3;
/// How far the player may wander in a temple, metres from its centre.
pub const TEMPLE_BOUNDS: f32 = 45.0;

/// A kind of tree (the variant drawn).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TreeKind {
    /// Douglas fir: tall, narrow, dark.
    DouglasFir,
    /// Western red cedar: tall, broad at the base.
    RedCedar,
    /// Bigleaf maple: broad crown.
    BigleafMaple,
    /// Red alder: slim, pale trunk.
    RedAlder,
}

/// The tree models of each kind, in the order the visuals load them: trunk radius 0.75 m
/// above the ground and height, metres, at model scale (measured from the models by
/// `present::models::trunk_radius`; a test checks them against the asset files).
pub const TREE_MODELS: [(TreeKind, &[(f32, f32)]); 4] = [
    (TreeKind::DouglasFir, &[(0.438, 30.0), (0.988, 50.6), (0.424, 29.9), (0.229, 19.4)]),
    (TreeKind::RedCedar, &[(0.530, 27.3), (1.083, 44.0)]),
    (TreeKind::BigleafMaple, &[(0.211, 18.3), (0.438, 26.5)]),
    (TreeKind::RedAlder, &[(0.242, 19.2), (0.395, 26.8)]),
];

/// The forest's tree spacing (a jittered grid), metres; [`TREE_KEEP`] is the share of grid
/// points that get a tree. Of the 21 x 21 grid points half are kept and those in clearings
/// and on paths dropped: some 170 trees (the tests accept 150 to 300), the density chosen
/// so that the development GPU draws the forest at 90 Hz from inside it (see
/// `present::quality`).
pub const TREE_SPACING: f32 = 6.0;
/// See [`TREE_SPACING`].
pub const TREE_KEEP: f32 = 0.5;

/// A tree.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tree {
    /// Where its trunk stands (y = 0).
    pub position: Vec3,
    /// Its kind.
    pub kind: TreeKind,
    /// Height, metres.
    pub height: f32,
    /// Trunk radius at the ground, metres.
    pub trunk_radius: f32,
    /// Turn about the vertical, radians.
    pub yaw: f32,
    /// Which of its kind's models ([`TREE_MODELS`]).
    pub variant: u32,
    /// The model's scale.
    pub scale: f32,
}

/// A kind of forest-floor detail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DetailKind {
    /// A boulder (blocks walking).
    Boulder,
    /// A fallen log (blocks walking).
    Log,
    /// A tree stump.
    Stump,
    /// A fern.
    Fern,
}

/// A detail on the forest floor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Detail {
    /// Its kind.
    pub kind: DetailKind,
    /// Centre on the ground.
    pub position: Vec3,
    /// Size: radius for boulders, stumps and ferns; half length for logs, metres.
    pub size: f32,
    /// Turn about the vertical, radians (a log's direction).
    pub yaw: f32,
    /// Which of the kind's variants is drawn.
    pub variant: u32,
}

/// A circle on the ground the player cannot walk into.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Collider {
    /// Centre (x, z).
    pub center: Vec2,
    /// Radius, metres.
    pub radius: f32,
}

/// A clearing: no trees inside.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Clearing {
    /// Centre (x, z).
    pub center: Vec2,
    /// Radius, metres.
    pub radius: f32,
}

/// The generated forest.
#[derive(Debug, Clone, PartialEq)]
pub struct Forest {
    /// The seed it was made from.
    pub seed: u64,
    /// Its trees.
    pub trees: Vec<Tree>,
    /// Its floor details.
    pub details: Vec<Detail>,
    /// Its clearings; the first is the start clearing at the origin.
    pub clearings: Vec<Clearing>,
    /// Its paths: segments (x, z) from one clearing to another.
    pub paths: Vec<(Vec2, Vec2)>,
    /// What blocks walking (trunks, boulders, logs as chains of circles).
    pub colliders: Vec<Collider>,
}

fn segment_distance(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_squared().max(1e-9)).clamp(0.0, 1.0);
    (a + ab * t - p).length()
}

impl Forest {
    /// Generates the forest for `seed` (the same seed gives the same forest).
    pub fn generate(seed: u64) -> Self {
        let mut rng = Rng::new(seed);
        let mut clearings = vec![Clearing { center: Vec2::ZERO, radius: START_CLEARING }];
        // Other clearings spread around the forest, not too close to each other.
        let mut attempts = 0;
        while clearings.len() < 8 && attempts < 400 {
            attempts += 1;
            let c = Vec2::new(rng.range(-48.0, 48.0), rng.range(-48.0, 48.0));
            let r = rng.range(4.0, 8.0);
            if clearings.iter().all(|k| (k.center - c).length() > k.radius + r + 10.0) {
                clearings.push(Clearing { center: c, radius: r });
            }
        }
        // Paths: from the start to each clearing, with a bend in the middle; and a ring
        // between neighbours by angle.
        let mut paths = Vec::new();
        for c in clearings.iter().skip(1) {
            let mid = c.center * 0.5 + Vec2::new(rng.range(-6.0, 6.0), rng.range(-6.0, 6.0));
            paths.push((Vec2::ZERO, mid));
            paths.push((mid, c.center));
        }
        let mut by_angle: Vec<Vec2> = clearings.iter().skip(1).map(|c| c.center).collect();
        by_angle.sort_by(|a, b| a.y.atan2(a.x).total_cmp(&b.y.atan2(b.x)));
        for i in 0..by_angle.len() {
            let (a, b) = (by_angle[i], by_angle[(i + 1) % by_angle.len()]);
            if (a - b).length() < 45.0 {
                paths.push((a, b));
            }
        }
        let open = |p: Vec2, margin: f32, clearings: &[Clearing], paths: &[(Vec2, Vec2)]| {
            clearings.iter().any(|c| (p - c.center).length() < c.radius + margin)
                || paths.iter().any(|(a, b)| segment_distance(p, *a, *b) < PATH_HALF_WIDTH + margin)
        };
        // Trees on a jittered grid, kept out of the clearings and paths.
        let mut trees = Vec::new();
        let spacing = TREE_SPACING;
        let n = (2.0 * FOREST_HALF / spacing) as i32;
        for i in 0..=n {
            for j in 0..=n {
                let p = Vec2::new(-FOREST_HALF + i as f32 * spacing, -FOREST_HALF + j as f32 * spacing)
                    + Vec2::new(rng.range(-0.4 * spacing, 0.4 * spacing), rng.range(-0.4 * spacing, 0.4 * spacing));
                let keep = rng.chance(TREE_KEEP);
                let pick = rng.unit();
                let size = rng.unit();
                let yaw = rng.range(0.0, std::f32::consts::TAU);
                if !keep || open(p, 1.0, &clearings, &paths) || p.x.abs() > FOREST_HALF + 4.0 || p.y.abs() > FOREST_HALF + 4.0 {
                    continue;
                }
                let kind = match pick {
                    x if x < 0.45 => TreeKind::DouglasFir,
                    x if x < 0.7 => TreeKind::RedCedar,
                    x if x < 0.87 => TreeKind::BigleafMaple,
                    _ => TreeKind::RedAlder,
                };
                // The model and its scale: the trunk that blocks walking is the model's own.
                let models = TREE_MODELS.iter().find(|m| m.0 == kind).map_or(&[(0.4, 25.0)][..], |m| m.1);
                let variant = ((size * models.len() as f32) as usize).min(models.len() - 1);
                let scale = 0.85 + 0.25 * ((size * 7.31).fract());
                let (trunk, height) = models[variant];
                trees.push(Tree { position: Vec3::new(p.x, 0.0, p.y), kind, height: height * scale, trunk_radius: trunk * scale, yaw, variant: variant as u32, scale });
            }
        }
        let mut colliders: Vec<Collider> =
            trees.iter().map(|t| Collider { center: Vec2::new(t.position.x, t.position.z), radius: t.trunk_radius }).collect();
        // Floor details: boulders and logs off the paths and clearings (they block walking),
        // stumps anywhere off the paths, ferns in clusters everywhere but the clearing middles.
        let mut details = Vec::new();
        let free_of = |p: Vec2, r: f32, colliders: &[Collider]| colliders.iter().all(|c| (c.center - p).length() > c.radius + r + 0.3);
        let place = |rng: &mut Rng, count: usize, kind: DetailKind, colliders: &mut Vec<Collider>, details: &mut Vec<Detail>| {
            let mut placed = 0;
            let mut tries = 0;
            while placed < count && tries < count * 40 {
                tries += 1;
                let p = Vec2::new(rng.range(-FOREST_HALF, FOREST_HALF), rng.range(-FOREST_HALF, FOREST_HALF));
                let yaw = rng.range(0.0, std::f32::consts::TAU);
                let variant = rng.below(3) as u32;
                let size = match kind {
                    DetailKind::Boulder => rng.range(0.4, 1.3),
                    DetailKind::Log => rng.range(1.5, 4.0),
                    DetailKind::Stump => rng.range(0.25, 0.55),
                    DetailKind::Fern => rng.range(0.3, 0.7),
                };
                let blocking = matches!(kind, DetailKind::Boulder | DetailKind::Log);
                let reach = size;
                if (blocking || kind == DetailKind::Stump) && open(p, reach + 0.5, &clearings, &paths) {
                    continue;
                }
                if kind == DetailKind::Fern && clearings.iter().any(|c| (p - c.center).length() < c.radius * 0.6) {
                    continue;
                }
                if kind != DetailKind::Fern && !free_of(p, reach, colliders) {
                    continue;
                }
                match kind {
                    DetailKind::Boulder => colliders.push(Collider { center: p, radius: size }),
                    DetailKind::Log => {
                        let dir = Vec2::new(yaw.cos(), -yaw.sin());
                        let steps = (size / 0.35).ceil() as i32;
                        for k in -steps..=steps {
                            colliders.push(Collider { center: p + dir * (k as f32 * size / steps as f32), radius: 0.35 });
                        }
                    }
                    _ => {}
                }
                details.push(Detail { kind, position: Vec3::new(p.x, 0.0, p.y), size, yaw, variant });
                placed += 1;
            }
        };
        place(&mut rng, 45, DetailKind::Boulder, &mut colliders, &mut details);
        place(&mut rng, 30, DetailKind::Log, &mut colliders, &mut details);
        place(&mut rng, 35, DetailKind::Stump, &mut colliders, &mut details);
        // Ferns: clusters of 4 to 9.
        let mut clusters = 0;
        while clusters < 70 {
            clusters += 1;
            let c = Vec2::new(rng.range(-FOREST_HALF, FOREST_HALF), rng.range(-FOREST_HALF, FOREST_HALF));
            if clearings.iter().any(|k| (c - k.center).length() < k.radius * 0.6) {
                continue;
            }
            let count = 4 + rng.below(6);
            for _ in 0..count {
                let p = c + Vec2::new(rng.range(-2.0, 2.0), rng.range(-2.0, 2.0));
                let size = rng.range(0.3, 0.7);
                let yaw = rng.range(0.0, std::f32::consts::TAU);
                let variant = rng.below(3) as u32;
                details.push(Detail { kind: DetailKind::Fern, position: Vec3::new(p.x, 0.0, p.y), size, yaw, variant });
            }
        }
        Self { seed, trees, details, clearings, paths, colliders }
    }
}

/// A box turned about the vertical by `yaw`, centred at `c`.
fn yawed(c: Vec3, yaw: f32, size: Vec3, colour: [f32; 3]) -> Instance {
    rotated_box(c, Quat::from_rotation_y(yaw), size, colour)
}

/// The boxes of a tree.
pub fn tree_boxes(kind: TreeKind, base: Vec3, height: f32, trunk: f32, yaw: f32, out: &mut Vec<Instance>) {
    let (bark, leaves, tiers, crown_from) = match kind {
        TreeKind::DouglasFir => ([0.33, 0.22, 0.14], [0.1, 0.27, 0.13], 5, 0.25),
        TreeKind::RedCedar => ([0.45, 0.22, 0.12], [0.18, 0.36, 0.16], 4, 0.18),
        TreeKind::BigleafMaple => ([0.36, 0.3, 0.22], [0.3, 0.48, 0.14], 0, 0.45),
        TreeKind::RedAlder => ([0.68, 0.68, 0.62], [0.33, 0.5, 0.22], 0, 0.5),
    };
    let w = trunk * 2.0;
    let trunk_h = if tiers > 0 { height * 0.95 } else { height * 0.6 };
    out.push(yawed(base + Vec3::Y * (trunk_h * 0.5), yaw, Vec3::new(w, trunk_h, w), bark));
    if tiers > 0 {
        let span = height * (1.0 - crown_from);
        let base_width = if kind == TreeKind::RedCedar { height * 0.26 } else { height * 0.2 };
        for i in 0..tiers {
            let f = i as f32 / tiers as f32;
            let width = base_width * (1.0 - f * 0.8);
            let tier_h = span / tiers as f32 * 1.15;
            let y = height * crown_from + span * f + tier_h * 0.5;
            let shade = 1.0 - 0.08 * (i % 2) as f32;
            out.push(yawed(base + Vec3::Y * y, yaw + i as f32 * 0.45, Vec3::new(width, tier_h, width), leaves.map(|c| c * shade)));
        }
    } else {
        let crown = height * 0.45;
        out.push(yawed(base + Vec3::Y * (height * 0.72), yaw, Vec3::new(crown, height * 0.45, crown * 0.9), leaves));
        out.push(yawed(base + Vec3::new(crown * 0.25, height * 0.86, -crown * 0.15), yaw + 0.6, Vec3::splat(crown * 0.6), leaves.map(|c| c * 0.88)));
    }
}

/// The boxes of the forest (trees and floor details).
pub fn forest_boxes(forest: &Forest) -> Vec<Instance> {
    let mut out = Vec::new();
    for t in &forest.trees {
        tree_boxes(t.kind, t.position, t.height, t.trunk_radius, t.yaw, &mut out);
    }
    for d in &forest.details {
        let p = d.position;
        match d.kind {
            DetailKind::Boulder => {
                let grey = [0.46, 0.47, 0.45].map(|c: f32| c * (0.9 + 0.08 * d.variant as f32));
                out.push(yawed(p + Vec3::Y * (d.size * 0.4), d.yaw, Vec3::new(d.size * 1.8, d.size * 0.9, d.size * 1.5), grey));
                out.push(yawed(p + Vec3::new(d.size * 0.3, d.size * 0.75, 0.0), d.yaw + 0.7, Vec3::splat(d.size * 0.9), grey.map(|c| c * 1.1)));
            }
            DetailKind::Log => {
                out.push(yawed(p + Vec3::Y * 0.3, d.yaw, Vec3::new(d.size * 2.0, 0.6, 0.6), [0.38, 0.27, 0.17]));
                out.push(yawed(p + Vec3::Y * 0.58, d.yaw, Vec3::new(d.size * 1.6, 0.06, 0.4), [0.3, 0.42, 0.18]));
            }
            DetailKind::Stump => {
                out.push(yawed(p + Vec3::Y * 0.25, d.yaw, Vec3::new(d.size * 2.0, 0.5, d.size * 2.0), [0.4, 0.3, 0.2]));
                out.push(yawed(p + Vec3::Y * 0.505, d.yaw, Vec3::new(d.size * 1.7, 0.02, d.size * 1.7), [0.72, 0.6, 0.42]));
            }
            DetailKind::Fern => {
                let green = [0.16, 0.42 + 0.05 * d.variant as f32, 0.14];
                for k in 0..3 {
                    let a = d.yaw + k as f32 * 1.05;
                    let r = Quat::from_rotation_y(a) * Quat::from_rotation_x(0.35);
                    out.push(rotated_box(p + Vec3::Y * (d.size * 0.25), r, Vec3::new(0.08, 0.04, d.size * 2.2), green));
                }
            }
        }
    }
    out
}


/// The forest level's look in the game's placeholder visuals (the box renderer's environment).
pub struct Environment {
    pub sky_zenith: [f32; 3],
    pub sky_horizon: [f32; 3],
    pub ground: [[f32; 3]; 2],
    pub ground_scale: f32,
    pub fog_colour: [f32; 3],
    pub fog_start: f32,
    pub fog_end: f32,
    pub fog_max: f32,
}

/// The forest level's environment (the game's `environment_for(Level::Forest)`).
pub fn forest_environment() -> Environment {
    Environment {
        sky_zenith: [0.32, 0.48, 0.72],
        sky_horizon: [0.74, 0.8, 0.78],
        ground: [[0.2, 0.27, 0.11], [0.3, 0.24, 0.14]],
        ground_scale: 3.0,
        fog_colour: [0.6, 0.68, 0.66],
        fog_start: 14.0,
        fog_end: 80.0,
        fog_max: 0.88,
    }
}
