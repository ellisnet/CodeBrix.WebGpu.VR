//! The play space: where the tracked room sits in the virtual world, and moving it with the
//! thumbsticks (smooth movement and snap turns).
//!
//! Head tracking and the controllers give poses in **room** coordinates: the tracking
//! origin is where the head was at the last recentre (its height included, so the eyes
//! are at about y = 0 there), +Y up, -Z the heading straight ahead at the recentre. The
//! application's **world** has its floor at y = 0. A [`PlaySpace`] maps room to world: a
//! turn about the vertical axis followed by a translation. Its vertical offset is the
//! calibrated eye height (the eyes are that far above the play space's floor at the
//! recentre), so leaning or crouching shows as a lower head in the world. Locomotion moves
//! and turns the play space, never the tracked poses themselves.
//!
//! ALTITUDE. The play space's floor may be lifted above the world floor: [`PlaySpace::altitude`]
//! metres (flying, a lift, a balcony). It is a term of its own, added on top of the translation,
//! so that nothing else that moves the play space touches it: native walking and snap turns
//! move only x and z, placing the head keeps the height, a recentre re-calibrates the eye
//! height and keeps the altitude, and setting the altitude moves only the height (a walking
//! step in the same frame is never lost).

use codebrix_hmd_core::Pose;
use codebrix_hmd_core::glam::{EulerRot, Quat, Vec2, Vec3};

/// Room to world: `world = rotation(yaw) * room + offset + (0, altitude, 0)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaySpace {
    /// Turn of the room about the world's vertical axis, radians (positive: left).
    pub yaw: f32,
    /// Where the room origin is above the play space's floor, metres: x and z in the world,
    /// `offset.y` the calibrated eye height above that floor.
    pub offset: Vec3,
    /// How far the play space's floor is above the world floor (y = 0), metres: 0 on the
    /// ground. Added to every room point taken into the world.
    pub altitude: f32,
}

/// The heading (yaw about +Y, radians, positive turning left) of an orientation.
pub fn heading_of(q: Quat) -> f32 {
    q.to_euler(EulerRot::YXZ).0
}

/// A horizontal unit vector for a heading: where -Z points after turning by `yaw`.
pub fn heading_forward(yaw: f32) -> Vec3 {
    Vec3::new(-yaw.sin(), 0.0, -yaw.cos())
}

/// An angle wrapped into -pi..pi.
pub fn wrap_angle(angle: f32) -> f32 {
    (angle + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

impl PlaySpace {
    /// The room at the world origin, not turned, with the eyes `eye_height` metres above
    /// the floor at the recentre.
    pub fn new(eye_height: f32) -> Self {
        Self { yaw: 0.0, offset: Vec3::new(0.0, eye_height, 0.0), altitude: 0.0 }
    }

    /// Where the room origin is in the world: the offset with the altitude added.
    pub fn origin(&self) -> Vec3 {
        self.offset + Vec3::Y * self.altitude
    }

    /// The room's turn as a rotation.
    pub fn rotation(&self) -> Quat {
        Quat::from_rotation_y(self.yaw)
    }

    /// A room point in the world.
    pub fn point_to_world(&self, p: Vec3) -> Vec3 {
        self.rotation() * p + self.origin()
    }

    /// A room direction in the world.
    pub fn direction_to_world(&self, d: Vec3) -> Vec3 {
        self.rotation() * d
    }

    /// A world point in the room.
    pub fn point_to_room(&self, p: Vec3) -> Vec3 {
        self.rotation().inverse() * (p - self.origin())
    }

    /// A room pose in the world.
    pub fn pose_to_world(&self, pose: &Pose) -> Pose {
        Pose::new((self.rotation() * pose.orientation).normalize(), self.point_to_world(pose.position))
    }

    /// The calibrated eye height (metres above the play space's floor of the eyes at the
    /// recentre; above the world floor when the altitude is 0).
    pub fn eye_height(&self) -> f32 {
        self.offset.y
    }

    /// Sets the calibrated eye height (moves the floor under the room; the altitude is kept).
    pub fn set_eye_height(&mut self, eye_height: f32) {
        self.offset.y = eye_height;
    }

    /// Lifts the play space's floor to `altitude` metres above the world floor; nothing else
    /// changes (the head moves straight up or down by the difference).
    pub fn set_altitude(&mut self, altitude: f32) {
        self.altitude = altitude;
    }

    /// Moves the room through the world by `delta` (world metres).
    pub fn translate(&mut self, delta: Vec3) {
        self.offset += delta;
    }

    /// Turns the room by `angle` radians (positive: left) about the vertical line through
    /// `pivot` (world): a snap turn about the head keeps the head where it is.
    pub fn turn_about(&mut self, angle: f32, pivot: Vec3) {
        let turn = Quat::from_rotation_y(angle);
        let horizontal = Vec3::new(self.offset.x - pivot.x, 0.0, self.offset.z - pivot.z);
        let moved = turn * horizontal;
        self.offset = Vec3::new(pivot.x + moved.x, self.offset.y, pivot.z + moved.z);
        self.yaw = wrap_angle(self.yaw + angle);
    }

    /// Places the room so that the head at `head_room` (room pose) is above `world_xz`
    /// (its y is ignored) with the world heading `world_heading` (radians).
    pub fn place_head(&mut self, head_room: &Pose, world_xz: Vec3, world_heading: f32) {
        self.yaw = wrap_angle(world_heading - heading_of(head_room.orientation));
        let p = self.rotation() * head_room.position;
        self.offset = Vec3::new(world_xz.x - p.x, self.offset.y, world_xz.z - p.z);
    }
}

/// Settings of [`Locomotion`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LocomotionSettings {
    /// Walking speed at full stick, metres per second.
    pub speed: f32,
    /// Angle of one snap turn, radians.
    pub snap_angle: f32,
    /// Shortest time between two snap turns, seconds.
    pub snap_dead_time: f32,
    /// A held turn stick snaps again after this long, seconds.
    pub snap_repeat: f32,
    /// Stick deflection ignored around the centre (0 to 1).
    pub deadzone: f32,
    /// Turn-stick deflection that snaps (0 to 1).
    pub snap_threshold: f32,
    /// The turn stick must come back within this deflection before the next snap (unless
    /// held for [`snap_repeat`](Self::snap_repeat)).
    pub snap_rearm: f32,
}

impl Default for LocomotionSettings {
    /// Walking pace (1.4 m/s), 30 degree snap turns with 0.25 s dead time. All values are
    /// CHOSEN; none is derived from a measurement.
    fn default() -> Self {
        Self {
            speed: 1.4,
            snap_angle: 30f32.to_radians(),
            snap_dead_time: 0.25,
            snap_repeat: 0.6,
            deadzone: 0.15,
            snap_threshold: 0.7,
            snap_rearm: 0.35,
        }
    }
}

/// What one locomotion update did.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LocomotionStep {
    /// How far the head moved through the world (horizontal metres).
    pub moved: Vec3,
    /// The snap turn made, radians (0: none).
    pub turned: f32,
    /// Stick speed asked for, 0 to 1 (for a comfort vignette).
    pub speed_fraction: f32,
}

/// Thumbstick locomotion: the move stick moves the head where it looks (forward and
/// sideways), the turn stick turns in snaps about the head.
#[derive(Debug, Clone, PartialEq)]
pub struct Locomotion {
    /// Its settings.
    pub settings: LocomotionSettings,
    armed: bool,
    since_snap: f32,
}

impl Locomotion {
    /// Locomotion with `settings`.
    pub fn new(settings: LocomotionSettings) -> Self {
        Self { settings, armed: true, since_snap: f32::INFINITY }
    }

    /// Applies the sticks for `dt` seconds: `head_room` is the tracked head (room),
    /// `move_stick` and `turn_stick` the two thumbsticks (x right, y forward, -1 to 1),
    /// `constrain` takes the head's world position before and the proposed one after
    /// moving and returns where it may go (collisions, bounds).
    pub fn update(
        &mut self,
        space: &mut PlaySpace,
        head_room: &Pose,
        move_stick: Vec2,
        turn_stick: Vec2,
        dt: f32,
        constrain: &dyn Fn(Vec3, Vec3) -> Vec3,
    ) -> LocomotionStep {
        let s = self.settings;
        let mut step = LocomotionStep::default();
        // Snap turns about the head.
        self.since_snap += dt;
        let x = turn_stick.x;
        if x.abs() < s.snap_rearm {
            self.armed = true;
        }
        let repeat = !self.armed && self.since_snap >= s.snap_repeat;
        if x.abs() >= s.snap_threshold && (self.armed || repeat) && self.since_snap >= s.snap_dead_time {
            let head = space.point_to_world(head_room.position);
            let angle = -x.signum() * s.snap_angle;
            space.turn_about(angle, head);
            step.turned = angle;
            self.armed = false;
            self.since_snap = 0.0;
        }
        // Smooth movement where the head looks.
        let magnitude = move_stick.length();
        if magnitude > s.deadzone {
            let scaled = move_stick / magnitude * ((magnitude - s.deadzone) / (1.0 - s.deadzone)).min(1.0);
            let world_heading = space.yaw + heading_of(head_room.orientation);
            let forward = heading_forward(world_heading);
            let right = Vec3::new(-forward.z, 0.0, forward.x);
            let wanted = (forward * scaled.y + right * scaled.x) * s.speed * dt;
            let from = space.point_to_world(head_room.position);
            let to = constrain(from, from + wanted);
            let moved = Vec3::new(to.x - from.x, 0.0, to.z - from.z);
            space.translate(moved);
            step.moved = moved;
            step.speed_fraction = scaled.length().min(1.0);
        }
        step
    }
}

/// The outer limit of a [`WalkArea`].
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum WalkBounds {
    /// No limit.
    #[default]
    None,
    /// A square centred on the world origin: x and z are each clamped to
    /// `-half_size..=half_size` (the forest game: its forest's half size less a margin).
    Square {
        /// Half the square's side, metres.
        half_size: f32,
    },
    /// A circle centred on the world origin: a point outside is pulled back onto it along
    /// its direction from the centre (the forest game's temple grounds).
    Circle {
        /// Its radius, metres.
        radius: f32,
    },
}

/// A round obstacle (a tree trunk, a boulder) the head is kept out of, seen from above.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WalkCollider {
    /// Its centre: world x and z, metres.
    pub center: Vec2,
    /// Its radius, metres (the body's radius is added).
    pub radius: f32,
}

/// A grid of ground cells that block walking (a temple's walls and columns), seen from
/// above: `columns` cells along +X and `rows` along +Z from `origin`, each `cell` metres
/// square, row-major.
#[derive(Debug, Clone, PartialEq)]
pub struct WalkGrid {
    /// The grid's corner: world x and z of the first cell's low corner, metres.
    pub origin: Vec2,
    /// A cell's side, metres.
    pub cell: f32,
    /// Cells along +X.
    pub columns: usize,
    /// Cells along +Z.
    pub rows: usize,
    /// Whether each cell blocks, row by row (row 0 at the lowest z), `columns * rows`.
    pub blocked: Vec<bool>,
}

impl WalkGrid {
    fn index(&self, p: Vec2) -> Option<usize> {
        if self.cell <= 0.0 {
            return None;
        }
        let q = ((p - self.origin) / self.cell).floor();
        (q.x >= 0.0 && q.y >= 0.0 && (q.x as usize) < self.columns && (q.y as usize) < self.rows).then(|| q.y as usize * self.columns + q.x as usize)
    }

    /// Whether a body of `radius` at `p` (x, z) overlaps a blocked cell.
    pub fn blocks(&self, p: Vec2, radius: f32) -> bool {
        if self.cell <= 0.0 || self.blocked.len() < self.columns * self.rows {
            return false;
        }
        let n = (radius / self.cell).ceil() as i32;
        for dz in -n..=n {
            for dx in -n..=n {
                let q = p + Vec2::new(dx as f32, dz as f32) * self.cell;
                if let Some(i) = self.index(q)
                    && self.blocked[i]
                {
                    // The cell's nearest point to p.
                    let lo = self.origin + ((q - self.origin) / self.cell).floor() * self.cell;
                    let nearest = p.clamp(lo, lo + Vec2::splat(self.cell));
                    if nearest.distance(p) < radius {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Where a body of `radius` may get moving from `from` to `to` (x, z): `to` if free;
    /// else sliding along one axis (x first, then z); else staying. A body already
    /// overlapping a blocked cell (put there by a recentre, say) may move anywhere, so it is
    /// never trapped.
    pub fn constrain(&self, from: Vec2, to: Vec2, radius: f32) -> Vec2 {
        if !self.blocks(to, radius) || self.blocks(from, radius) {
            return to;
        }
        for slide in [Vec2::new(to.x, from.y), Vec2::new(from.x, to.y)] {
            if !self.blocks(slide, radius) {
                return slide;
            }
        }
        from
    }
}

/// Where the head may go when locomotion moves it, applied at every step (so that walking
/// and its collisions run on the frame path: the application decides WHERE the player may walk,
/// the runtime keeps every step inside it). Heights are never changed.
///
/// Order of the rules, as the game applies them: the head is pushed out of every
/// [`WalkCollider`] (by `radius + body_radius`, three passes over the list, so that
/// neighbouring obstacles settle; a head exactly at a centre is pushed back towards where
/// it came from), then kept inside the [`WalkBounds`], then the [`WalkGrid`] decides (slide
/// or stay; never trapped).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WalkArea {
    /// The outer limit.
    pub bounds: WalkBounds,
    /// Round obstacles.
    pub colliders: Vec<WalkCollider>,
    /// Blocked cells, if any.
    pub grid: Option<WalkGrid>,
    /// The body's radius around the head, metres (the forest game's player radius: 0.25).
    pub body_radius: f32,
}

impl WalkArea {
    /// No limits: walk anywhere.
    pub fn free() -> Self {
        Self::default()
    }

    /// Where the head may go when it wants to move from `from` to `to` (world; the height
    /// of `to` is kept).
    pub fn constrain(&self, from: Vec3, to: Vec3) -> Vec3 {
        let mut p = Vec2::new(to.x, to.z);
        if !self.colliders.is_empty() {
            for _ in 0..3 {
                for c in &self.colliders {
                    let d = p - c.center;
                    let min = c.radius + self.body_radius;
                    let len = d.length();
                    if len < min {
                        let dir = if len > 1e-5 { d / len } else { (Vec2::new(from.x, from.z) - c.center).normalize_or(Vec2::X) };
                        p = c.center + dir * min;
                    }
                }
            }
        }
        match self.bounds {
            WalkBounds::None => {}
            WalkBounds::Square { half_size } => {
                let h = half_size.max(0.0);
                p = Vec2::new(p.x.clamp(-h, h), p.y.clamp(-h, h));
            }
            WalkBounds::Circle { radius } => {
                if p.length() > radius.max(0.0) {
                    p = p.normalize_or_zero() * radius.max(0.0);
                }
            }
        }
        if let Some(grid) = &self.grid {
            p = grid.constrain(Vec2::new(from.x, from.z), p, self.body_radius);
        }
        Vec3::new(p.x, to.y, p.y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn free(_: Vec3, to: Vec3) -> Vec3 {
        to
    }

    #[test]
    fn room_points_map_to_the_world_and_back() {
        let mut s = PlaySpace::new(1.6);
        s.yaw = 0.7;
        s.offset = Vec3::new(3.0, 1.6, -2.0);
        let p = Vec3::new(0.2, -0.3, 0.5);
        assert!((s.point_to_room(s.point_to_world(p)) - p).length() < 1e-5);
        assert!((s.point_to_world(Vec3::ZERO) - s.offset).length() < 1e-6);
        assert_eq!(s.eye_height(), 1.6);
    }

    #[test]
    fn the_move_stick_moves_where_the_head_looks() {
        let mut space = PlaySpace::new(1.6);
        let mut loco = Locomotion::new(LocomotionSettings::default());
        // Looking 90 degrees left (west, -X) and a little down.
        let head = Pose::new(Quat::from_euler(EulerRot::YXZ, 90f32.to_radians(), -0.3, 0.0), Vec3::ZERO);
        for _ in 0..90 {
            loco.update(&mut space, &head, Vec2::new(0.0, 1.0), Vec2::ZERO, 1.0 / 90.0, &free);
        }
        let p = space.point_to_world(head.position);
        assert!((p.x + 1.4).abs() < 0.01 && p.z.abs() < 0.01, "{p}");
        assert!((p.y - 1.6).abs() < 1e-6);
        // Strafing right while looking west goes north (-Z).
        let start = space.point_to_world(head.position);
        loco.update(&mut space, &head, Vec2::new(1.0, 0.0), Vec2::ZERO, 1.0, &free);
        let d = space.point_to_world(head.position) - start;
        assert!((d.z + 1.4).abs() < 0.01 && d.x.abs() < 0.01, "{d}");
        // Inside the deadzone nothing moves.
        let before = space;
        loco.update(&mut space, &head, Vec2::new(0.1, 0.1), Vec2::ZERO, 1.0, &free);
        assert_eq!(before, space);
    }

    #[test]
    fn snap_turns_turn_about_the_head_once_per_flick() {
        let mut space = PlaySpace::new(1.6);
        space.offset = Vec3::new(5.0, 1.6, 5.0);
        let mut loco = Locomotion::new(LocomotionSettings::default());
        // The head stands 1 m to the right of the room origin.
        let head = Pose::new(Quat::IDENTITY, Vec3::new(1.0, 0.0, 0.0));
        let before = space.point_to_world(head.position);
        let dt = 1.0 / 90.0;
        let mut turns = 0;
        // Stick held right for 0.5 s: one snap (the repeat comes after 0.6 s).
        for _ in 0..45 {
            if loco.update(&mut space, &head, Vec2::ZERO, Vec2::new(1.0, 0.0), dt, &free).turned != 0.0 {
                turns += 1;
            }
        }
        assert_eq!(turns, 1);
        assert!((space.yaw + 30f32.to_radians()).abs() < 1e-5, "right turns right (negative yaw)");
        let after = space.point_to_world(head.position);
        assert!((after - before).length() < 1e-5, "the head stays put: {before} {after}");
        // Back to the centre and flicked left twice, quickly.
        for x in [0.0, -1.0, 0.0, -1.0] {
            for _ in 0..30 {
                loco.update(&mut space, &head, Vec2::ZERO, Vec2::new(x, 0.0), dt, &free);
            }
        }
        assert!((space.yaw - 30f32.to_radians()).abs() < 1e-5, "{}", space.yaw.to_degrees());
        assert!((space.point_to_world(head.position) - before).length() < 1e-5);
    }

    #[test]
    fn place_head_puts_the_head_where_asked() {
        let mut space = PlaySpace::new(1.2);
        let head = Pose::new(Quat::from_rotation_y(0.4), Vec3::new(0.3, -0.1, 0.2));
        space.place_head(&head, Vec3::new(10.0, 99.0, -4.0), 1.0);
        let world = space.pose_to_world(&head);
        assert!((world.position - Vec3::new(10.0, 1.1, -4.0)).length() < 1e-5, "{}", world.position);
        assert!((heading_of(world.orientation) - 1.0).abs() < 1e-5);
    }

    /// The altitude lifts every room point by itself and nothing else moves it: walking, a
    /// snap turn and placing the head keep it; setting it moves only the height; room to
    /// world and back still round-trip.
    #[test]
    fn the_altitude_lifts_the_room_and_survives_walking_turning_and_placing() {
        let mut space = PlaySpace::new(1.6);
        space.offset = Vec3::new(2.0, 1.6, -3.0);
        space.yaw = 0.3;
        let head = Pose::new(Quat::from_rotation_y(0.2), Vec3::new(0.1, -0.05, 0.2));
        let ground = space.point_to_world(head.position);
        space.set_altitude(12.5);
        let up = space.point_to_world(head.position);
        assert!((up - ground - Vec3::new(0.0, 12.5, 0.0)).length() < 1e-5, "straight up: {ground} {up}");
        assert_eq!(space.eye_height(), 1.6, "the eye height is its own");
        assert!((space.point_to_room(up) - head.position).length() < 1e-5);
        assert!((space.origin() - Vec3::new(2.0, 14.1, -3.0)).length() < 1e-6);
        // Walking (one second at full stick) and a snap turn: the altitude stays.
        let mut loco = Locomotion::new(LocomotionSettings::default());
        for _ in 0..90 {
            loco.update(&mut space, &head, Vec2::new(0.0, 1.0), Vec2::ZERO, 1.0 / 90.0, &free);
        }
        loco.update(&mut space, &head, Vec2::ZERO, Vec2::new(1.0, 0.0), 1.0 / 90.0, &free);
        assert_eq!(space.altitude, 12.5);
        assert!((space.point_to_world(head.position).y - up.y).abs() < 1e-5);
        // Placing the head: x/z and heading as asked, the height kept.
        space.place_head(&head, Vec3::new(-7.0, 0.0, 4.0), 1.0);
        let placed = space.point_to_world(head.position);
        assert!((placed - Vec3::new(-7.0, up.y, 4.0)).length() < 1e-5, "{placed}");
        assert_eq!(space.altitude, 12.5);
    }

    /// A tree in the way: the head slides round it and stays outside trunk plus body; the
    /// square edge holds (the forest game's `walking_into_a_tree_slides_around_it_and_the_edge_holds`).
    #[test]
    fn walking_into_a_tree_slides_around_it_and_the_edge_holds() {
        let tree = WalkCollider { center: Vec2::new(3.0, -2.0), radius: 0.4 };
        let area = WalkArea { bounds: WalkBounds::Square { half_size: 57.0 }, colliders: vec![tree], grid: None, body_radius: 0.25 };
        let at = Vec3::new(3.0, 0.0, -2.0);
        let got = area.constrain(at + Vec3::new(2.0, 1.6, 0.0), at + Vec3::new(0.05, 1.6, 0.0));
        let d = Vec2::new(got.x - 3.0, got.z + 2.0).length();
        assert!(d >= 0.4 + 0.25 - 0.02, "{d}");
        assert_eq!(got.y, 1.6);
        assert!(area.constrain(Vec3::ZERO, Vec3::new(500.0, 1.0, 0.0)).x <= 57.0 + 1e-4);
        let round = WalkArea { bounds: WalkBounds::Circle { radius: 30.0 }, ..WalkArea::free() };
        assert!((round.constrain(Vec3::ZERO, Vec3::new(0.0, 1.0, 100.0)).z - 30.0).abs() < 1e-4);
    }

    /// A wall of blocked cells: walking into it stops short, diagonally slides along it, and
    /// a head inside it may leave (the forest game's `temple_walls_block_slide_and_never_trap`).
    #[test]
    fn grid_walls_block_slide_and_never_trap() {
        // A wall along x = 1 from z = -5 to 5.
        let mut grid = WalkGrid { origin: Vec2::new(-10.0, -10.0), cell: 0.25, columns: 80, rows: 80, blocked: vec![false; 6400] };
        for k in 0..=40 {
            let i = grid.index(Vec2::new(1.1, -5.0 + k as f32 * 0.25)).unwrap();
            grid.blocked[i] = true;
        }
        let r = 0.25;
        assert!(grid.blocks(Vec2::new(1.0, 0.0), r) && !grid.blocks(Vec2::new(0.0, 0.0), r));
        assert_eq!(grid.constrain(Vec2::new(0.6, 0.0), Vec2::new(0.9, 0.0), r), Vec2::new(0.6, 0.0));
        assert_eq!(grid.constrain(Vec2::new(0.6, 0.0), Vec2::new(0.9, 0.3), r), Vec2::new(0.6, 0.3));
        assert_eq!(grid.constrain(Vec2::new(1.1, 0.0), Vec2::new(1.6, 0.0), r), Vec2::new(1.6, 0.0));
        let area = WalkArea { bounds: WalkBounds::Circle { radius: 30.0 }, colliders: Vec::new(), grid: Some(grid), body_radius: r };
        assert_eq!(area.constrain(Vec3::new(0.6, 1.6, 0.0), Vec3::new(0.9, 1.6, 0.0)), Vec3::new(0.6, 1.6, 0.0));
        // Locomotion walking north-east into the wall slides north along it.
        let mut space = PlaySpace::new(1.6);
        space.offset = Vec3::new(0.6, 1.6, 0.0);
        let mut loco = Locomotion::new(LocomotionSettings::default());
        let head = Pose::new(Quat::from_rotation_y(-45f32.to_radians()), Vec3::ZERO);
        for _ in 0..90 {
            loco.update(&mut space, &head, Vec2::new(0.0, 1.0), Vec2::ZERO, 1.0 / 90.0, &|a, b| area.constrain(a, b));
        }
        assert!(space.offset.x < 0.76 && space.offset.z < -0.8, "slid along the wall: {}", space.offset);
    }

    #[test]
    fn constrained_movement_stops_at_obstacles() {
        let mut space = PlaySpace::new(1.6);
        let mut loco = Locomotion::new(LocomotionSettings::default());
        let wall = |from: Vec3, to: Vec3| if to.z < -1.0 { Vec3::new(to.x, to.y, -1.0) } else { to.lerp(from, 0.0) };
        for _ in 0..200 {
            loco.update(&mut space, &Pose::IDENTITY, Vec2::new(0.0, 1.0), Vec2::ZERO, 1.0 / 90.0, &wall);
        }
        assert!((space.offset.z + 1.0).abs() < 1e-5);
    }
}
