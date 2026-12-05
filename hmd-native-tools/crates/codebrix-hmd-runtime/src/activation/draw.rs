//! How the runtime draws the motion controllers during and after their activation: boxes
//! in the controllers' plate colours with their L and R letters, a parked controller's
//! pulsing menu button and bouncing arrow (green and still when a tap would count, flashing
//! red after a refused tap), the see-through camera "ghosts", HOLD TO STRAIGHTEN's green
//! plate flash and the menu's pointing rays.
//!
//! The runtime draws them for every application, so that every application shows the
//! controllers the same way. Every box is drawn with the runtime's box renderer
//! ([`crate::boxes`]).
//!
//! Coordinates: a controller's pose is the origin of its own calibration frame (the LED
//! ring's centre, where the LED tracking places it), in `codebrix_hmd_core`'s axes, metres;
//! its -Z is the direction it points (the pointing rays, the heading alignment). In that
//! frame the LED ring itself lies in the X-Y plane around the Z axis (the controllers'
//! stored LED positions: radius 45 to 59 mm, within about 1 cm of z = 0; see
//! `codebrix_hmd_wmr::controller::config::LedConfig`). The drawn model is a stand-in, not
//! the ring's shape: its coloured "plate" is a flat 11 x 11 cm box lying across the X-Z
//! plane (thin along +Y), with the handle behind and below it. So the plate lies at 90
//! degrees to the real ring (turned about X): the POINTING direction (-Z) and the centre
//! agree with the real controller, the plate's tilt does not. This is deliberate and stays:
//! the picture with its L and R plates is the one wearers align with (matching where it
//! points and where its centre is, which is what the tap is judged by), and it is judged
//! good for that on the headset. Do not "correct" the plate's orientation.

use codebrix_hmd_core::glam::{Quat, Vec2, Vec3, Vec4};
use codebrix_hmd_core::{Hand, Pose};

use crate::boxes::{Instance, ghost, rotated_box, see_through, unlit};

/// Where the menu button sits on the drawn controller (controller frame), metres.
pub const MENU_BUTTON: Vec3 = Vec3::new(-0.016, -0.006, 0.095);

/// How a drawn controller is marked this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControllerLook {
    /// Following the hand: solid.
    Active,
    /// Following the hand; HOLD TO STRAIGHTEN (or STRAIGHTEN ON RETURN) has just set its
    /// heading from the cameras: its plate lit green for a moment (a small confirmation).
    Straightened,
    /// Parked (not following the hand until a short tap of its MENU button aligns it):
    /// striped, with its menu button pulsing magenta and a bouncing yellow arrow over it.
    Parked,
    /// Parked, and a tap would align it now (the cameras see it held where it is shown):
    /// as [`ControllerLook::Parked`] with the arrow green and still (the ready cue).
    ParkedReady,
    /// Parked, and its menu tap was just refused: as [`ControllerLook::Parked`] with the
    /// arrow and button flashing red.
    ParkedRefused,
}

impl ControllerLook {
    /// Whether the controller is drawn as parked.
    pub fn parked(self) -> bool {
        matches!(self, ControllerLook::Parked | ControllerLook::ParkedReady | ControllerLook::ParkedRefused)
    }
}

/// The colour of a controller's plate (its LED ring's stand-in): orange left, blue right.
pub fn plate_colour(hand: Hand) -> [f32; 3] {
    if hand == Hand::Left { [1.0, 0.55, 0.1] } else { [0.3, 0.7, 1.0] }
}

/// The boxes of a controller at `pose` (its -Z points ahead). The pose's origin is the LED
/// ring's centre, so the coloured plate, the ring's stand-in, is centred on it and the
/// handle lies behind and below. (A model with the handle centred on the origin and the
/// plate 6 cm ahead and 3 cm above it was tried and was wrong: a controller drawn where the
/// LEDs put it showed its ring 6.7 cm away from the real ring, and its parked picture asked
/// to be matched against that.) The second box is the plate.
pub fn controller_boxes(hand: Hand, pose: Pose, out: &mut Vec<Instance>) {
    out.push(rotated_box(pose.position + pose.orientation * Vec3::new(0.0, -0.03, 0.06), pose.orientation, Vec3::new(0.05, 0.04, 0.14), [0.15, 0.15, 0.17]));
    out.push(rotated_box(pose.position, pose.orientation, Vec3::new(0.11, 0.02, 0.11), plate_colour(hand)));
    out.push(rotated_box(pose.position + pose.orientation * MENU_BUTTON, pose.orientation, Vec3::new(0.016, 0.01, 0.014), [0.35, 0.35, 0.38]));
    letter_boxes(hand, pose, out);
}

/// A parked controller's ghost: the controller where the cameras see it (display only,
/// see `codebrix_hmd_tracking::controllers::GhostPose`: the menu button alignment rule
/// forbids using it for anything else), every box in its plate's colour and drawn
/// see-through ([`see_through`], `fade` 0 to 1), its letter solid: unlike the striped
/// parked picture and the solid active controller.
pub fn ghost_boxes(hand: Hand, pose: Pose, fade: f32, out: &mut Vec<Instance>) {
    let start = out.len();
    controller_boxes(hand, pose, out);
    let colour = plate_colour(hand);
    let letters = out.len() - letter_count(hand);
    for (k, b) in out[start..].iter_mut().enumerate() {
        if start + k < letters {
            b.colour = Vec4::new(colour[0], colour[1], colour[2], 1.0);
            *b = see_through(*b, fade);
        }
    }
}

/// How many boxes [`letter_boxes`] draws for `hand`.
pub fn letter_count(hand: Hand) -> usize {
    if hand == Hand::Left { 2 } else { 5 }
}

/// The hand's letter, "L" or "R", in near-black strokes lying on the coloured plate of the
/// controller (its top face, 1 cm above the controller's origin), written to be read from
/// behind the controller: the letter's top points along the controller's -Z (ahead), its
/// right along +X. Strokes 6 mm wide and 1.5 mm raised, the letter 6 cm tall and 3.6 cm
/// wide (about 5 degrees tall at arm's length), so that the two controllers are told apart
/// at a glance (OBSERVED in play: the colours alone, orange left and blue right, were not
/// enough).
pub fn letter_boxes(hand: Hand, pose: Pose, out: &mut Vec<Instance>) {
    const INK: [f32; 3] = [0.03, 0.03, 0.04];
    const W: f32 = 0.006;
    const H: f32 = 0.0015;
    // The plate's top face (the plate box: centred on the origin, 2 cm thick).
    let centre = Vec3::new(0.0, 0.01 + H * 0.5, 0.0);
    let (half_w, half_h) = (0.018f32, 0.03f32);
    // A stroke from `a` to `b` in letter coordinates (x right, y up), metres.
    let mut stroke = |a: Vec2, b: Vec2| {
        let mid = (a + b) * 0.5;
        let d = b - a;
        let length = d.length() + W;
        // Letter up is the controller's -Z; the stroke's long side along its direction.
        let angle = d.x.atan2(d.y);
        let local = Quat::from_rotation_y(-angle);
        let at = centre + Vec3::new(mid.x, 0.0, -mid.y);
        out.push(unlit(rotated_box(pose.position + pose.orientation * at, pose.orientation * local, Vec3::new(W, H, length), INK)));
    };
    let (l, r, t, m, bottom) = (-half_w, half_w, half_h, 0.0f32, -half_h);
    match hand {
        Hand::Left => {
            stroke(Vec2::new(l, bottom), Vec2::new(l, t));
            stroke(Vec2::new(l, bottom), Vec2::new(r, bottom));
        }
        Hand::Right => {
            stroke(Vec2::new(l, bottom), Vec2::new(l, t));
            stroke(Vec2::new(l, t), Vec2::new(r - W, t));
            stroke(Vec2::new(r, t), Vec2::new(r, m));
            stroke(Vec2::new(l, m), Vec2::new(r - W, m));
            stroke(Vec2::new(0.0, m), Vec2::new(r, bottom));
        }
    }
}

/// For a parked controller (not following the hand until a menu tap): the menu button
/// large, bright magenta and pulsing (1.5 pulses a second), and a bold yellow arrow
/// bouncing above it, its tip pointing down at the button (upright in the world, tip 2.5 to
/// 5.5 cm above the button at 1.2 bounces a second, a 9 cm shaft, two 6 cm barbs).
/// `time` in seconds drives the pulse and the bounce. Four boxes: the button light, the
/// shaft, two barbs.
pub fn parked_hint_boxes(pose: Pose, time: f32, out: &mut Vec<Instance>) {
    let button = pose.position + pose.orientation * MENU_BUTTON;
    let glow = 0.55 + 0.45 * (time * std::f32::consts::TAU * 1.5).sin().abs();
    out.push(unlit(rotated_box(button + pose.orientation * Vec3::Y * 0.004, pose.orientation, Vec3::new(0.03, 0.016, 0.026), [glow, 0.2 * glow, 0.95 * glow])));
    let yellow = [1.0, 0.92, 0.05];
    let yaw = Quat::from_rotation_y(crate::playspace::heading_of(pose.orientation));
    let bounce = 0.5 + 0.5 * (time * std::f32::consts::TAU * 1.2).sin();
    let tip = button + Vec3::Y * (0.025 + 0.03 * bounce);
    out.push(unlit(rotated_box(tip + Vec3::Y * 0.075, yaw, Vec3::new(0.02, 0.09, 0.02), yellow)));
    for side in [-1.0f32, 1.0] {
        // Each barb runs from the tip up and out at 40 degrees from the vertical.
        let r = yaw * Quat::from_rotation_z(-side * 40f32.to_radians());
        out.push(unlit(rotated_box(tip + r * Vec3::Y * 0.028, r, Vec3::new(0.018, 0.06, 0.018), yellow)));
    }
}

/// A refused menu tap: the parked hint's boxes (arrow and button) flash red, four times a
/// second, so that the wearer sees the tap did nothing (with the central hint saying what
/// to change).
pub fn refused_flash(boxes: &mut [Instance], time: f32) {
    let on = (time * 8.0).floor() as i64 % 2 == 0;
    for b in boxes {
        let lit = b.colour.w;
        b.colour = if on { Vec4::new(1.0, 0.1, 0.05, lit) } else { Vec4::new(0.25, 0.02, 0.02, lit) };
    }
}

/// A parked controller that a tap would align: the hint's boxes green (with the arrow
/// still: drawn at one fixed moment).
pub fn ready_colour(boxes: &mut [Instance]) {
    for b in boxes {
        let lit = b.colour.w;
        b.colour = Vec4::new(0.15, 1.0, 0.25, lit);
    }
}

/// A controller as it is drawn this frame: its boxes, marked as `look` says, at `time`
/// seconds (the parked button's pulse and the arrow's bounce).
pub fn controller_drawing(hand: Hand, pose: Pose, look: ControllerLook, time: f32, out: &mut Vec<Instance>) {
    let start = out.len();
    controller_boxes(hand, pose, out);
    if look == ControllerLook::Straightened {
        // The plate (the second box) lit green for the moment.
        out[start + 1] = unlit(out[start + 1]);
        out[start + 1].colour = Vec4::new(0.2, 1.0, 0.3, 0.0);
    }
    if look.parked() {
        for b in &mut out[start..] {
            *b = ghost(*b);
        }
        let arrow_start = out.len();
        // Ready: the arrow stops bouncing (drawn at one fixed moment) and turns green.
        parked_hint_boxes(pose, if look == ControllerLook::ParkedReady { 0.0 } else { time }, out);
        match look {
            ControllerLook::ParkedRefused => refused_flash(&mut out[arrow_start..], time),
            ControllerLook::ParkedReady => ready_colour(&mut out[arrow_start..]),
            _ => {}
        }
    }
}

/// A controller's pointing ray from `start` to `end` (world): a thin bar in the hand's
/// colour (orange left, light blue right) and a white 5 cm cube where it ends.
pub fn pointer_boxes(hand: Hand, start: Vec3, end: Vec3, out: &mut Vec<Instance>) {
    let d = end - start;
    let len = d.length();
    if len > 1e-3 {
        let r = Quat::from_rotation_arc(Vec3::NEG_Z, d / len);
        let colour = if hand == Hand::Left { [1.0, 0.6, 0.15] } else { [0.4, 0.8, 1.0] };
        out.push(unlit(rotated_box(start + d * 0.5, r, Vec3::new(0.012, 0.012, len), colour)));
        out.push(unlit(rotated_box(end, r, Vec3::splat(0.05), [1.0, 1.0, 1.0])));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The letters lie on the coloured plate (within its 11 x 11 cm top face, just above
    /// it), L with two strokes and R with five, and they differ.
    #[test]
    fn each_controller_carries_its_letter_on_the_plate() {
        let pose = Pose::new(Quat::IDENTITY, Vec3::ZERO);
        for (hand, strokes) in [(Hand::Left, 2), (Hand::Right, 5)] {
            let mut out = Vec::new();
            letter_boxes(hand, pose, &mut out);
            assert_eq!(out.len(), strokes, "{hand:?}");
            for b in &out {
                let c = b.model.w_axis.truncate();
                let half = (b.model.x_axis.truncate().abs() + b.model.y_axis.truncate().abs() + b.model.z_axis.truncate().abs()) * 0.5;
                assert!(c.x - half.x >= -0.055 && c.x + half.x <= 0.055, "{hand:?}: {c} {half}");
                assert!(c.z - half.z >= -0.055 && c.z + half.z <= 0.055, "{hand:?}: {c} {half}");
                assert!((c.y - half.y - 0.01).abs() < 1e-4, "{hand:?}: on the plate's top face: {c} {half}");
            }
        }
    }

    /// The model's origin is the LED ring's centre: the plate (the ring's stand-in) is
    /// centred on it. A ghost is the same model, see-through in the plate's colour, with
    /// its letter solid.
    #[test]
    fn the_plate_is_at_the_origin_and_a_ghost_is_see_through() {
        let pose = Pose::new(Quat::IDENTITY, Vec3::new(0.3, 1.0, -0.5));
        for hand in [Hand::Left, Hand::Right] {
            let mut solid = Vec::new();
            controller_boxes(hand, pose, &mut solid);
            assert!((solid[1].model.w_axis.truncate() - pose.position).length() < 1e-6);
            let mut ghost = Vec::new();
            ghost_boxes(hand, pose, 0.5, &mut ghost);
            assert_eq!(ghost.len(), solid.len());
            let letters = letter_count(hand);
            let c = plate_colour(hand);
            for b in &ghost[..ghost.len() - letters] {
                assert_eq!(b.colour.truncate().to_array(), c);
                assert!((b.colour.w - 4.5).abs() < 1e-6, "see-through, half faded in: {}", b.colour.w);
            }
            for (g, s) in ghost[ghost.len() - letters..].iter().zip(&solid[solid.len() - letters..]) {
                assert_eq!(g.colour, s.colour, "the letter is drawn as on the controller");
            }
        }
    }

    #[test]
    fn a_parked_controller_shows_a_bouncing_arrow_over_its_menu_button() {
        let pose = Pose::new(Quat::IDENTITY, Vec3::new(0.2, 1.4, -0.5));
        let mut plain = Vec::new();
        controller_drawing(Hand::Left, pose, ControllerLook::Active, 0.0, &mut plain);
        let mut parked = Vec::new();
        controller_drawing(Hand::Left, pose, ControllerLook::Parked, 0.0, &mut parked);
        assert_eq!(parked.len(), plain.len() + 4, "button light and a three-part arrow");
        let shaft = parked[plain.len() + 1].model.w_axis.y;
        assert!(shaft > 1.4 + MENU_BUTTON.y + 0.09, "{shaft}");
        assert!(parked[..plain.len()].iter().all(|b| b.colour.w >= 2.0), "striped");
        let mut out = Vec::new();
        parked_hint_boxes(Pose::IDENTITY, 0.0, &mut out);
        let low = out[1].model.w_axis.y;
        out.clear();
        parked_hint_boxes(Pose::IDENTITY, 0.2, &mut out);
        assert!(out[1].model.w_axis.y > low + 0.01, "it bounces");
    }

    /// Ready: the arrow green and still; refused: red (flashing); straightened: the plate
    /// green and unlit.
    #[test]
    fn the_arrow_and_plate_say_ready_refused_and_straightened() {
        let pose = Pose::new(Quat::IDENTITY, Vec3::new(0.2, 1.4, -0.5));
        let n = {
            let mut v = Vec::new();
            controller_boxes(Hand::Right, pose, &mut v);
            v.len()
        };
        let draw = |look, t| {
            let mut v = Vec::new();
            controller_drawing(Hand::Right, pose, look, t, &mut v);
            v
        };
        let ready = draw(ControllerLook::ParkedReady, 0.37);
        assert!(ready[n..].iter().all(|b| b.colour.truncate() == Vec3::new(0.15, 1.0, 0.25)));
        assert_eq!(ready[n + 1].model, draw(ControllerLook::ParkedReady, 0.81)[n + 1].model, "still");
        let refused = draw(ControllerLook::ParkedRefused, 0.0);
        assert!(refused[n..].iter().all(|b| b.colour.x > 0.9 && b.colour.y < 0.2));
        let straightened = draw(ControllerLook::Straightened, 0.0);
        assert_eq!(straightened[1].colour, Vec4::new(0.2, 1.0, 0.3, 0.0));
        assert_eq!(straightened.len(), n);
    }
}
