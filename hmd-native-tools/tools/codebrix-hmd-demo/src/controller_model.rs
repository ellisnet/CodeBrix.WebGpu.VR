//! What the motion controllers look like in the scene, what their pointing rays hit, and
//! the pointing targets. Everything is built from boxes, large and in strong colours, so
//! that it can be read without sharp vision.
//!
//! A controller is drawn in its own frame (codebrix-hmd-core axes: +X right, +Y up, -Z the
//! pointing direction; origin at the centre of its LED ring, as in the factory
//! calibration):
//! * the **ring**: twelve bars around the LED ring (radius: the LEDs' mean distance from
//!   the ring's axis in the calibration: 52 mm on both development controllers, whose
//!   calibrations the source tree carries as test fixtures in
//!   `crates/codebrix-hmd-wmr/tests/fixtures/`, the LEDs themselves 44.6 to 58.8 mm out), in
//!   the hand's colour (left orange, right sky blue);
//! * the **handle**: a 15 cm bar from below the ring down and back towards the wearer, in
//!   a darker shade of the hand's colour;
//! * the **front**: a white bar and arrowhead pointing forward out of the ring, and the
//!   pointing **ray** in the hand's colour, ending in a bright **spot** where it hits the
//!   floor, a wall, a pillar or a target;
//! * the inputs, each changing something large: the **trigger** block under the ring
//!   grows forward (1 to 8 cm) and turns from dim olive to bright yellow, and the ray gets
//!   thicker and brighter; **grip** blocks on both sides of the handle turn red and widen;
//!   **menu** turns its block magenta, **system** (Windows) its block white; on a tray
//!   behind the ring facing the wearer, the **thumbstick** panel (6 cm) carries a white
//!   marker that moves with the stick and turns yellow when the stick is clicked, and the
//!   **trackpad** panel turns dark green when touched, bright green when clicked, with a
//!   white marker where the finger is.
//!
//! Ring and handle are drawn **striped** (a "ghost") while the controller's position is
//! only the stand-in, and **solid** once a position estimator tracks it. A controller that
//! is **parked** (connected but not aligned yet: it hovers at a fixed place in front of the
//! wearer and does not follow the physical controller) is drawn striped, pulsing slowly
//! between dim and bright, inside a large pulsing white halo, and without a ray: it cannot
//! be mistaken for one that follows the hand. Its **menu button** (the one that aligns it)
//! is drawn large and pulsing bright magenta, and a bold yellow **arrow** bounces above
//! it, its tip pointing down at the button; the arrow turns green and stops bouncing while
//! a tap would align it (the cameras see it held where it is shown: the ready cue).
//! With LED tracking on, the parked controller's camera **ghost** (where the cameras see the
//! physical controller; `codebrix_hmd_tracking::controllers::GhostPose`) is drawn too: its
//! ring and handle see-through in the hand's colour, to line up with the parked picture.
//! The ghost is for drawing only (menu button alignment rule): nothing else uses it.

use codebrix_hmd_display::codebrix_hmd_core::glam::{Quat, Vec3};
use codebrix_hmd_display::codebrix_hmd_core::{ControllerButton, ControllerInput, Hand};
use codebrix_hmd_tracking::controllers::{ControllerPhase, ControllerView, HeadingAlignment};

use crate::scene::{Aabb, Instance, ghost, oriented_box, see_through, unlit};

/// The left controller's colour: orange.
pub const LEFT_COLOUR: [f32; 3] = [1.0, 0.5, 0.05];
/// The right controller's colour: sky blue.
pub const RIGHT_COLOUR: [f32; 3] = [0.1, 0.72, 1.0];

/// A hand's colour.
pub fn hand_colour(hand: Hand) -> [f32; 3] {
    match hand {
        Hand::Left => LEFT_COLOUR,
        Hand::Right => RIGHT_COLOUR,
    }
}

/// Ring radius used when the calibration has no LEDs or gives an implausible radius
/// (chosen). The LEDs' mean radius in the development controllers' calibrations (the test
/// fixtures in `crates/codebrix-hmd-wmr/tests/fixtures/`) is 52 mm (single LEDs 44.6 to
/// 58.8 mm); 57 mm is close to the outermost LEDs, a slightly generous drawing size.
pub const DEFAULT_RING_RADIUS: f32 = 0.057;
/// How far a ray reaches when it hits nothing, metres (past the compass walls at 12 m).
pub const MAX_RAY: f32 = 14.0;
/// The ray starts this far in front of the ring centre (the tip of the arrowhead).
const NOSE_TIP: f32 = 0.085;
/// Most instances one controller needs (ring, handle, front, inputs, ray, spot).
pub const PER_CONTROLLER_SLOTS: usize = 72;

/// Pointing targets: bearing (degrees clockwise from north), distance (m), height of the
/// centre (m), edge (m). Cubes in an arc 2.5 m away, half a metre below eye height.
pub const TARGETS: [(f32, f32, f32, f32); 5] = [
    (-45.0, 2.5, 1.1, 0.25),
    (-22.0, 2.5, 1.1, 0.25),
    (0.0, 2.5, 1.1, 0.25),
    (22.0, 2.5, 1.1, 0.25),
    (45.0, 2.5, 1.1, 0.25),
];

/// Centre of target `i`.
pub fn target_centre(i: usize) -> Vec3 {
    let (bearing, distance, height, _) = TARGETS[i];
    let b = bearing.to_radians();
    Vec3::new(b.sin() * distance, height, -b.cos() * distance)
}

/// The box of target `i`.
pub fn target_box(i: usize) -> Aabb {
    let half = Vec3::splat(TARGETS[i].3 * 0.5);
    Aabb { min: target_centre(i) - half, max: target_centre(i) + half }
}

/// How a target looks this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TargetState {
    /// A ray points at it.
    pub pointed: bool,
    /// A ray points at it with its trigger pulled at least half way: that hand.
    pub fired: Option<Hand>,
}

/// The targets' boxes: dull violet-grey; pale and a little larger when pointed at; in the
/// hand's colour, unlit and larger still when pointed at with the trigger pulled.
pub fn target_instances(states: &[TargetState; TARGETS.len()]) -> Vec<Instance> {
    (0..TARGETS.len())
        .map(|i| {
            let edge = TARGETS[i].3;
            let at = target_centre(i);
            let s = states[i];
            match (s.fired, s.pointed) {
                (Some(hand), _) => unlit(cube(at, edge * 1.3, hand_colour(hand))),
                (None, true) => cube(at, edge * 1.12, [0.92, 0.92, 0.95]),
                (None, false) => cube(at, edge, [0.36, 0.33, 0.48]),
            }
        })
        .collect()
}

fn cube(at: Vec3, edge: f32, colour: [f32; 3]) -> Instance {
    oriented_box(at, Vec3::X, Vec3::Y, Vec3::Z, Vec3::splat(edge), colour)
}

/// Where a ray hits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// The point hit.
    pub point: Vec3,
    /// The surface's outward normal there.
    pub normal: Vec3,
    /// Distance from the ray's origin.
    pub distance: f32,
    /// The target hit, if it was one.
    pub target: Option<usize>,
}

/// The nearest hit of a ray from `origin` along the unit vector `dir` among the scene's
/// boxes (`colliders`), the targets and the floor, within [`MAX_RAY`].
pub fn cast(origin: Vec3, dir: Vec3, colliders: &[Aabb]) -> Option<Hit> {
    let mut best: Option<Hit> = None;
    let mut consider = |distance: f32, normal: Vec3, target: Option<usize>| {
        if distance > 0.01 && distance <= MAX_RAY && best.is_none_or(|b| distance < b.distance) {
            best = Some(Hit { point: origin + dir * distance, normal, distance, target });
        }
    };
    if dir.y < -1e-6 && origin.y > 0.0 {
        consider(-origin.y / dir.y, Vec3::Y, None);
    }
    for c in colliders {
        if let Some((d, n)) = c.hit(origin, dir) {
            consider(d, n, None);
        }
    }
    for i in 0..TARGETS.len() {
        if let Some((d, n)) = target_box(i).hit(origin, dir) {
            consider(d, n, Some(i));
        }
    }
    best
}

/// Two unit vectors perpendicular to `n` and to each other.
fn perpendiculars(n: Vec3) -> (Vec3, Vec3) {
    let helper = if n.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
    let a = n.cross(helper).normalize();
    (a, n.cross(a))
}

/// A controller's pose for drawing: position and orientation (controller to world).
#[derive(Clone, Copy, Debug)]
struct Body {
    position: Vec3,
    orientation: Quat,
}

impl Body {
    /// A box given in controller coordinates (centre and axes) in the world.
    fn part(&self, center: Vec3, x: Vec3, y: Vec3, z: Vec3, size: Vec3, colour: [f32; 3]) -> Instance {
        let q = self.orientation;
        oriented_box(self.position + q * center, q * x, q * y, q * z, size, colour)
    }

    fn block(&self, center: Vec3, size: Vec3, colour: [f32; 3]) -> Instance {
        self.part(center, Vec3::X, Vec3::Y, Vec3::Z, size, colour)
    }
}

fn scale(c: [f32; 3], k: f32) -> [f32; 3] {
    [c[0] * k, c[1] * k, c[2] * k]
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

const WHITE: [f32; 3] = [1.0, 1.0, 1.0];
const IDLE: [f32; 3] = [0.2, 0.2, 0.23];

/// The start and direction of a controller's pointing ray.
pub fn ray(position: Vec3, orientation: Quat) -> (Vec3, Vec3) {
    let dir = (orientation * Vec3::NEG_Z).normalize();
    (position + dir * NOSE_TIP, dir)
}

/// The ring radius from a calibration's LEDs (their mean distance from the axis), or
/// [`DEFAULT_RING_RADIUS`].
pub fn ring_radius(leds: &[codebrix_hmd_display::codebrix_hmd_core::TrackingLed]) -> f32 {
    if leds.is_empty() {
        return DEFAULT_RING_RADIUS;
    }
    let r = leds.iter().map(|l| l.position.truncate().length()).sum::<f32>() / leds.len() as f32;
    if (0.03..0.1).contains(&r) { r } else { DEFAULT_RING_RADIUS }
}

/// How bright a parked controller is at `seconds`: a slow pulse (0.6 per second) between
/// 0.3 and 1.
pub fn parked_pulse(seconds: f32) -> f32 {
    0.3 + 0.7 * (0.5 + 0.5 * (seconds * std::f32::consts::TAU * 0.6).sin())
}

/// Appends the boxes of one tracked controller (with a pose) and its ray. `hit` is where
/// its ray hits (from [`cast`] with [`ray`]); `seconds` drives the pulsing of a parked
/// controller (which has no ray).
pub fn controller_instances(view: &ControllerView, hit: Option<&Hit>, ring: f32, seconds: f32, out: &mut Vec<Instance>) {
    let Some(pose) = view.pose else { return };
    let start = out.len();
    let body = Body { position: pose.position, orientation: pose.orientation };
    let parked = view.heading == HeadingAlignment::Parked;
    let pulse = if parked { parked_pulse(seconds) } else { 1.0 };
    let colour = scale(hand_colour(view.hand), pulse);
    let input = view.input.unwrap_or_default();
    let solid = |i: Instance| if pose.position_tracked { i } else { ghost(i) };

    // Ring: twelve bars around the LED ring.
    for k in 0..12 {
        let a = (k as f32 + 0.5) / 12.0 * std::f32::consts::TAU;
        let radial = Vec3::new(a.cos(), a.sin(), 0.0);
        let tangent = Vec3::new(-a.sin(), a.cos(), 0.0);
        let length = 2.0 * ring * (std::f32::consts::PI / 12.0).sin() + 0.008;
        out.push(solid(body.part(radial * ring, tangent, radial, Vec3::Z, Vec3::new(length, 0.014, 0.016), colour)));
    }
    // Handle: 15 cm from below the ring, down and back (30 degrees from vertical).
    let down_back = Vec3::new(0.0, -0.866, 0.5);
    let top = Vec3::new(0.0, -ring + 0.01, 0.02);
    out.push(solid(body.part(
        top + down_back * 0.075,
        Vec3::X,
        down_back,
        Vec3::X.cross(down_back),
        Vec3::new(0.036, 0.15, 0.042),
        scale(colour, 0.45),
    )));
    // Front: a white bar and an arrowhead pointing forward.
    out.push(unlit(body.block(Vec3::new(0.0, 0.0, -0.04), Vec3::new(0.014, 0.014, 0.06), WHITE)));
    for side in [-1.0f32, 1.0] {
        let along = Vec3::new(side * 0.6, 0.0, 0.8).normalize();
        let center = Vec3::new(0.0, 0.0, -NOSE_TIP) + along * 0.02;
        out.push(unlit(body.part(center, along, Vec3::Y, along.cross(Vec3::Y), Vec3::new(0.045, 0.014, 0.012), WHITE)));
    }
    // Trigger: grows forward under the ring and turns from olive to yellow.
    let t = input.trigger.clamp(0.0, 1.0);
    let length = 0.012 + 0.07 * t;
    out.push(unlit(body.block(
        Vec3::new(0.0, -ring - 0.02, -0.005 - length * 0.5),
        Vec3::new(0.026, 0.026, length),
        mix([0.32, 0.3, 0.06], [1.0, 0.95, 0.1], t),
    )));
    // Grip: blocks on both sides of the handle.
    let grip = input.buttons.contains(ControllerButton::Grip) || input.grip.is_some_and(|g| g > 0.5);
    for side in [-1.0f32, 1.0] {
        let width = if grip { 0.024 } else { 0.012 };
        let center = top + down_back * 0.08 + Vec3::X * side * (0.018 + width * 0.5);
        out.push(unlit(body.part(
            center,
            Vec3::X,
            down_back,
            Vec3::X.cross(down_back),
            Vec3::new(width, 0.08, 0.034),
            if grip { [1.0, 0.12, 0.08] } else { IDLE },
        )));
    }
    // The tray behind the ring, facing up and back towards the wearer.
    let u = Vec3::X;
    let v = Vec3::new(0.0, 1.0, -1.0).normalize();
    let n = Vec3::new(0.0, 1.0, 1.0).normalize();
    let tray = Vec3::new(0.0, -0.035, 0.085);
    let on_tray = |du: f32, dv: f32, dn: f32| tray + u * du + v * dv + n * dn;
    let panel = |du: f32, colour: [f32; 3]| body.part(on_tray(du, 0.0, 0.0), u, v, n, Vec3::new(0.06, 0.06, 0.006), colour);
    let marker = |du: f32, at: (f32, f32), colour: [f32; 3]| {
        body.part(on_tray(du + at.0 * 0.021, at.1 * 0.021, 0.008), u, v, n, Vec3::new(0.02, 0.02, 0.012), colour)
    };
    // Thumbstick (left panel): a marker that moves with the stick, yellow when clicked.
    let stick = input.thumbstick.clamp(-codebrix_hmd_display::codebrix_hmd_core::glam::Vec2::ONE, codebrix_hmd_display::codebrix_hmd_core::glam::Vec2::ONE);
    let clicked = input.buttons.contains(ControllerButton::ThumbstickClick);
    out.push(unlit(panel(-0.034, if clicked { [1.0, 0.9, 0.1] } else { [0.13, 0.13, 0.18] })));
    out.push(unlit(marker(-0.034, (stick.x, stick.y), if clicked { [0.1, 0.1, 0.1] } else { WHITE })));
    // Trackpad (right panel): green when touched, bright green when clicked; the marker
    // shows where the finger is.
    let touched = input.buttons.contains(ControllerButton::TrackpadTouch) || input.trackpad.is_some();
    let pad = if input.buttons.contains(ControllerButton::TrackpadClick) {
        [0.35, 1.0, 0.4]
    } else if touched {
        [0.08, 0.42, 0.12]
    } else {
        [0.11, 0.16, 0.12]
    };
    out.push(unlit(panel(0.034, pad)));
    if let Some(at) = input.trackpad {
        let at = at.clamp(-codebrix_hmd_display::codebrix_hmd_core::glam::Vec2::ONE, codebrix_hmd_display::codebrix_hmd_core::glam::Vec2::ONE);
        out.push(unlit(marker(0.034, (at.x, at.y), WHITE)));
    }
    // Menu (magenta) and system (white) buttons, nearer the wearer on the tray.
    let button = |du: f32, on: bool, colour: [f32; 3]| {
        unlit(body.part(on_tray(du, -0.047, 0.004), u, v, n, Vec3::new(0.03, 0.022, 0.012), if on { colour } else { IDLE }))
    };
    out.push(button(-0.03, input.buttons.contains(ControllerButton::Menu), [1.0, 0.15, 0.9]));
    out.push(button(0.03, input.buttons.contains(ControllerButton::System), WHITE));

    if parked {
        // The menu button to press: larger, bright magenta, pulsing; and an arrow bouncing
        // above it, pointing down at it.
        let menu = on_tray(-0.03, -0.047, 0.004);
        let glow = 0.55 + 0.45 * (seconds * std::f32::consts::TAU * 1.5).sin().abs();
        out.push(unlit(body.part(menu, u, v, n, Vec3::new(0.04, 0.03, 0.016), scale([1.0, 0.2, 0.95], glow))));
        // The ready cue: green and still while a tap would count.
        let (arrow_time, arrow_colour) = if view.tap_ready { (0.0, READY_GREEN) } else { (seconds, ARROW_YELLOW) };
        out.extend(menu_arrow(&body, menu, arrow_time, arrow_colour));
        // The camera ghost: ring and handle where the cameras see the controller,
        // see-through in the hand's colour.
        if let Some(g) = view.ghost {
            let gbody = Body { position: g.position, orientation: g.orientation };
            let hand = hand_colour(view.hand);
            for k in 0..12 {
                let a = (k as f32 + 0.5) / 12.0 * std::f32::consts::TAU;
                let radial = Vec3::new(a.cos(), a.sin(), 0.0);
                let tangent = Vec3::new(-a.sin(), a.cos(), 0.0);
                let length = 2.0 * ring * (std::f32::consts::PI / 12.0).sin() + 0.008;
                out.push(see_through(gbody.part(radial * ring, tangent, radial, Vec3::Z, Vec3::new(length, 0.014, 0.016), hand), g.fade));
            }
            out.push(see_through(gbody.part(top + down_back * 0.075, Vec3::X, down_back, Vec3::X.cross(down_back), Vec3::new(0.036, 0.15, 0.042), hand), g.fade));
        }
        // Waiting to be aligned: a large white halo around the ring, pulsing with it; no ray.
        for k in 0..12 {
            let a = (k as f32 + 0.5) / 12.0 * std::f32::consts::TAU;
            let radial = Vec3::new(a.cos(), a.sin(), 0.0);
            let tangent = Vec3::new(-a.sin(), a.cos(), 0.0);
            let r = ring * 2.0;
            let length = 2.0 * r * (std::f32::consts::PI / 12.0).sin() * 0.7;
            out.push(ghost(unlit(body.part(radial * r, tangent, radial, Vec3::Z, Vec3::new(length, 0.012, 0.012), scale(WHITE, pulse)))));
        }
        return;
    }

    // The ray: thicker and brighter with the trigger, wider further out so it stays
    // visible; dim when no data arrives.
    let (origin, dir) = ray(pose.position, pose.orientation);
    let reach = hit.map_or(MAX_RAY, |h| h.distance);
    let mut ray_colour = mix(scale(colour, 0.55 + 0.45 * t), WHITE, (t - 0.6).max(0.0) / 0.4 * 0.5);
    if view.phase == ControllerPhase::Silent {
        ray_colour = scale(ray_colour, 0.35);
    }
    let (a, b) = perpendiculars(dir);
    let mut d = 0.0;
    while d < reach && out.len() - start < PER_CONTROLLER_SLOTS - 2 {
        // Pieces get longer further out (25 cm near the hand).
        let step = 0.25 * (1.0 + d / 3.0);
        let length = step.min(reach - d);
        let width = (0.008 + 0.016 * t) * (1.0 + (d + length * 0.5) / 2.0);
        out.push(unlit(oriented_box(origin + dir * (d + length * 0.5), a, b, dir, Vec3::new(width, width, length), ray_colour)));
        d += step;
    }
    // The spot where it hits: a square in the hand's colour with a white centre, larger
    // further away.
    if let Some(h) = hit {
        let size = 0.1 + 0.04 * h.distance;
        let (x, y) = perpendiculars(h.normal);
        out.push(unlit(oriented_box(h.point + h.normal * 0.005, x, y, h.normal, Vec3::new(size, size, 0.004), mix(colour, WHITE, 0.2))));
        out.push(unlit(oriented_box(h.point + h.normal * 0.01, x, y, h.normal, Vec3::new(size * 0.4, size * 0.4, 0.004), WHITE)));
    }
}

/// The parked controller's arrow: yellow while waiting.
const ARROW_YELLOW: [f32; 3] = [1.0, 0.92, 0.05];
/// The parked controller's arrow while a tap would align it (the ready cue).
const READY_GREEN: [f32; 3] = [0.15, 1.0, 0.25];

/// The bold arrow above a parked controller's menu button: upright in the world, its tip
/// 2.5 to 5.5 cm above the button (bouncing 1.2 times a second), a 9 cm shaft and a head of
/// two 6 cm barbs in the plane facing the wearer, pointing down at the button.
fn menu_arrow(body: &Body, button: Vec3, seconds: f32, colour: [f32; 3]) -> [Instance; 3] {
    // World up and the controller's sideways axis, in the controller's frame.
    let up = (body.orientation.inverse() * Vec3::Y).normalize();
    let side = (Vec3::X - up * Vec3::X.dot(up)).normalize_or(Vec3::Z);
    let facing = side.cross(up);
    let bounce = 0.5 + 0.5 * (seconds * std::f32::consts::TAU * 1.2).sin();
    let tip = button + up * (0.025 + 0.03 * bounce);
    let shaft = body.part(tip + up * (0.03 + 0.045), side, facing, up, Vec3::new(0.02, 0.02, 0.09), colour);
    let (c, s) = (40f32.to_radians().cos(), 40f32.to_radians().sin());
    let barb = |sign: f32| {
        let d = (up * c + side * sign * s).normalize();
        body.part(tip + d * 0.028, d, facing, d.cross(facing), Vec3::new(0.06, 0.018, 0.018), colour)
    };
    [unlit(shaft), unlit(barb(1.0)), unlit(barb(-1.0))]
}

/// Appends the boxes of a controller that is calibrating (or has no orientation yet): a
/// striped cube in the hand's colour, pulsing, where the hand is expected (`position`),
/// turned like the head (`heading`).
pub fn calibrating_instances(hand: Hand, position: Vec3, heading: Quat, seconds: f32, out: &mut Vec<Instance>) {
    let pulse = 0.55 + 0.45 * (seconds * std::f32::consts::TAU * 1.5).sin().abs();
    let edge = 0.06 + 0.02 * pulse;
    let x = heading * Vec3::X;
    let z = heading * Vec3::Z;
    out.push(ghost(unlit(oriented_box(position, x, Vec3::Y, z, Vec3::splat(edge), scale(hand_colour(hand), pulse)))));
}

/// The input as a short text: what is held and where the stick and pad are.
pub fn describe_input(input: &ControllerInput) -> String {
    let mut parts = Vec::new();
    if input.trigger >= 0.02 {
        parts.push(format!("trigger {:.2}", input.trigger));
    }
    for b in input.buttons.iter() {
        parts.push(b.name().to_string());
    }
    if input.thumbstick.length() >= 0.1 {
        parts.push(format!("stick ({:+.2}, {:+.2})", input.thumbstick.x, input.thumbstick.y));
    }
    if let Some(p) = input.trackpad {
        parts.push(format!("pad ({:+.2}, {:+.2})", p.x, p.y));
    }
    if parts.is_empty() { "nothing".to_string() } else { parts.join(" ") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use codebrix_hmd_display::codebrix_hmd_core::glam::Vec2;
    use codebrix_hmd_display::codebrix_hmd_core::{ButtonSet, ControllerPose};
    use std::time::Instant;

    fn view(hand: Hand, input: ControllerInput, tracked: bool, heading: HeadingAlignment) -> ControllerView {
        ControllerView {
            hand,
            phase: ControllerPhase::Tracking,
            found_at: Instant::now(),
            pose: Some(ControllerPose {
                orientation: Quat::IDENTITY,
                position: Vec3::new(0.2, 1.1, -0.4),
                position_tracked: tracked,
                angular_velocity: Vec3::ZERO,
            }),
            heading,
            aligned_at: None,
            input: Some(input),
            battery: None,
            sample_rate_hz: 200.0,
            ghost: None,
            tap_ready: false,
            samples: 0,
        }
    }

    /// A parked controller with a camera ghost draws the ghost see-through (ring and
    /// handle, 13 boxes in the hand's colour) and, when a tap would count, a green, still
    /// arrow: what the tap judgement assumes the wearer sees (the menu button alignment
    /// rule).
    #[test]
    fn a_parked_controller_shows_its_ghost_and_the_ready_cue() {
        use codebrix_hmd_tracking::controllers::GhostPose;
        let mut v = view(Hand::Right, ControllerInput::default(), false, HeadingAlignment::Parked);
        let mut plain = Vec::new();
        controller_instances(&v, None, DEFAULT_RING_RADIUS, 0.3, &mut plain);
        v.ghost = Some(GhostPose { position: Vec3::new(0.1, 1.0, -0.35), orientation: Quat::from_rotation_y(0.4), fade: 0.8 });
        let mut with_ghost = Vec::new();
        controller_instances(&v, None, DEFAULT_RING_RADIUS, 0.3, &mut with_ghost);
        let see_through: Vec<&Instance> = with_ghost.iter().filter(|i| i.colour.w > 3.5).collect();
        assert_eq!(see_through.len(), 13);
        assert_eq!(with_ghost.len(), plain.len() + 13);
        assert!(see_through.iter().all(|i| (i.colour.w - 4.8).abs() < 1e-6 && i.colour.truncate().to_array() == hand_colour(Hand::Right)));
        let green = |list: &[Instance]| list.iter().filter(|i| i.colour.truncate().to_array() == READY_GREEN).count();
        assert_eq!(green(&with_ghost), 0);
        v.tap_ready = true;
        let mut ready = Vec::new();
        controller_instances(&v, None, DEFAULT_RING_RADIUS, 0.3, &mut ready);
        assert_eq!(green(&ready), 3, "the arrow is green");
        let mut later = Vec::new();
        controller_instances(&v, None, DEFAULT_RING_RADIUS, 0.7, &mut later);
        let arrow = |list: &[Instance]| list.iter().find(|i| i.colour.truncate().to_array() == READY_GREEN).unwrap().model;
        assert_eq!(arrow(&ready), arrow(&later), "and still");
    }

    #[test]
    fn rays_hit_the_floor_walls_and_targets() {
        let colliders = crate::scene::colliders();
        // Straight down from 1 m (away from the orange square underfoot): the floor.
        let h = cast(Vec3::new(2.0, 1.0, 2.0), Vec3::NEG_Y, &colliders).unwrap();
        assert!((h.distance - 1.0).abs() < 1e-4 && h.normal == Vec3::Y && h.target.is_none(), "{h:?}");
        // Over the white arrow on the orange square underfoot: its top, 3.5 cm up.
        let h = cast(Vec3::new(0.0, 1.0, -0.3), Vec3::NEG_Y, &colliders).unwrap();
        assert!((h.distance - 0.965).abs() < 1e-4, "{h:?}");
        // At the middle target from the side of the body.
        let from = Vec3::new(0.2, 1.1, -0.4);
        let dir = (target_centre(2) - from).normalize();
        let h = cast(from, dir, &colliders).unwrap();
        assert_eq!(h.target, Some(2));
        assert!(h.normal.z > 0.9, "{}", h.normal);
        // Straight up: the magenta cross 10 m up; beside it, nothing within reach.
        assert!((cast(Vec3::new(0.0, 1.0, 0.0), Vec3::Y, &colliders).unwrap().distance - 8.8).abs() < 1e-3);
        assert!(cast(Vec3::new(3.0, 1.0, 3.0), Vec3::Y, &colliders).is_none());
        // Horizontally north at 3 m height, above the targets, past the pillars and beside
        // the letter: the north wall's face, 11.85 m away.
        let h = cast(Vec3::new(-1.5, 3.0, 0.0), Vec3::NEG_Z, &colliders).unwrap();
        assert!((h.distance - 11.85).abs() < 1e-3 && h.normal == Vec3::Z, "{h:?}");
    }

    #[test]
    fn every_input_changes_the_drawing() {
        let colliders = crate::scene::colliders();
        let draw = |input: ControllerInput| {
            let v = view(Hand::Right, input, false, HeadingAlignment::Aligned);
            let p = v.pose.unwrap();
            let (o, d) = ray(p.position, p.orientation);
            let mut out = Vec::new();
            controller_instances(&v, cast(o, d, &colliders).as_ref(), DEFAULT_RING_RADIUS, 0.0, &mut out);
            out
        };
        let idle = draw(ControllerInput::default());
        assert!(idle.len() <= PER_CONTROLLER_SLOTS);
        let pressed = |b: ControllerButton| ControllerInput { buttons: ButtonSet::EMPTY.with(b, true), ..Default::default() };
        let variants = [
            ControllerInput { trigger: 1.0, ..Default::default() },
            pressed(ControllerButton::Grip),
            pressed(ControllerButton::Menu),
            pressed(ControllerButton::System),
            pressed(ControllerButton::ThumbstickClick),
            pressed(ControllerButton::TrackpadClick),
            pressed(ControllerButton::TrackpadTouch),
            ControllerInput { thumbstick: Vec2::new(1.0, 0.0), ..Default::default() },
            ControllerInput { trackpad: Some(Vec2::new(-0.5, 0.5)), ..Default::default() },
        ];
        for input in variants {
            assert_ne!(draw(input), idle, "{input:?}");
        }
        // The thumbstick marker moves at least 2 cm at full deflection.
        let moved = draw(ControllerInput { thumbstick: Vec2::new(1.0, 0.0), ..Default::default() });
        let travel = idle.iter().zip(&moved).map(|(a, b)| (a.model.w_axis - b.model.w_axis).length()).fold(0.0, f32::max);
        assert!(travel >= 0.02, "{travel}");
    }

    #[test]
    fn untracked_controllers_are_ghosts_and_parked_ones_pulse_without_a_ray() {
        let draw = |tracked: bool, heading: HeadingAlignment, seconds: f32| {
            let mut out = Vec::new();
            controller_instances(&view(Hand::Left, ControllerInput::default(), tracked, heading), None, DEFAULT_RING_RADIUS, seconds, &mut out);
            out
        };
        let ghosts = |list: &[Instance]| list.iter().filter(|i| i.colour.w > 1.5).count();
        assert_eq!(ghosts(&draw(false, HeadingAlignment::Aligned, 0.0)), 13, "ring and handle");
        assert_eq!(ghosts(&draw(true, HeadingAlignment::Aligned, 0.0)), 0);
        // Ray pieces are the only boxes at least 10 cm long along their z axis.
        let ray_length = |list: &[Instance]| {
            list.iter().map(|i| i.model.z_axis.truncate().length()).filter(|l| *l >= 0.1).sum::<f32>()
        };
        assert!(ray_length(&draw(false, HeadingAlignment::Aligned, 0.0)) > 5.0);
        // Parked: no ray, a striped halo of 12 more bars, and a pulse of at least 2:1.
        let parked = draw(false, HeadingAlignment::Parked, 0.0);
        assert_eq!(ray_length(&parked), 0.0);
        assert_eq!(ghosts(&parked), 25);
        // The arrow over the menu button: three yellow boxes, bouncing; gone once aligned.
        let yellow = |list: &[Instance]| list.iter().filter(|i| i.colour.truncate().to_array() == [1.0, 0.92, 0.05]).map(|i| i.model.w_axis.truncate()).collect::<Vec<_>>();
        let (a, b) = (yellow(&draw(false, HeadingAlignment::Parked, 0.0)), yellow(&draw(false, HeadingAlignment::Parked, 0.2)));
        assert_eq!((a.len(), b.len()), (3, 3));
        assert!((a[0] - b[0]).length() > 0.01, "it bounces");
        assert!(yellow(&draw(false, HeadingAlignment::Aligned, 0.0)).is_empty());
        assert!(yellow(&draw(true, HeadingAlignment::Optical, 0.0)).is_empty());
        let brightness = |s: f32| draw(false, HeadingAlignment::Parked, s)[0].colour.truncate().length();
        let (lo, hi) = (0..40).map(|k| brightness(k as f32 * 0.05)).fold((f32::MAX, 0.0f32), |(a, b), v| (a.min(v), b.max(v)));
        assert!(hi > 2.0 * lo, "{lo} {hi}");
    }

    #[test]
    fn targets_light_up_when_fired_at() {
        let mut states = [TargetState::default(); TARGETS.len()];
        let idle = target_instances(&states);
        states[1].pointed = true;
        states[3] = TargetState { pointed: true, fired: Some(Hand::Left) };
        let lit = target_instances(&states);
        assert_eq!(idle[0], lit[0]);
        assert!(lit[1].model.x_axis.x > idle[1].model.x_axis.x);
        assert_eq!(lit[3].colour.truncate().to_array(), LEFT_COLOUR);
        assert_eq!(lit[3].colour.w, 0.0);
    }

    #[test]
    fn the_ring_radius_comes_from_the_leds() {
        use codebrix_hmd_display::codebrix_hmd_core::TrackingLed;
        let leds: Vec<TrackingLed> = (0..8)
            .map(|i| {
                let a = i as f32;
                TrackingLed { position: Vec3::new(a.cos() * 0.06, a.sin() * 0.06, 0.004), normal: Vec3::Z }
            })
            .collect();
        assert!((ring_radius(&leds) - 0.06).abs() < 1e-5);
        assert_eq!(ring_radius(&[]), DEFAULT_RING_RADIUS);
    }
}
