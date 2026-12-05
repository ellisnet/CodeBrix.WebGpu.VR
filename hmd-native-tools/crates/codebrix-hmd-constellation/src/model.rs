// The ring self-occlusion test (`ring_hides`, `conical_frustum_hit`) is adapted from the
// Monado branch dev-constellation-controller-tracking of Jan Schmidt
// (https://gitlab.freedesktop.org/thaytan/monado), commit
// b1c850a015d2d3776414b31168e8f135990c0d8f, file src/xrt/drivers/wmr/wmr_controller_base.c
// (conical_frustum_ray_intersect, wmr_controller_base_check_led_visibility and the
// WMR_RING_* dimensions): Copyright 2020-2021, N Madsen; Copyright 2020-2023, Collabora,
// Ltd.; Copyright 2020-2023, Jan Schmidt. Licensed under the Boost Software License 1.0
// (BSL-1.0); see THIRD-PARTY-NOTICES.txt in the workspace root.

//! The LED constellation of one controller, and which of its LEDs a camera can see.
//!
//! Fed by `codebrix-hmd-tracking`'s `controller_position` (a model per controller as it
//! connects, [`LedModel::from_calibration`]); used by [`crate::search`] for every
//! hypothesis and match, and by [`crate::sim`] to render observations.
//!
//! The positions and normals come from each controller's own calibration (read from
//! the controller's firmware by `codebrix_hmd_wmr::controller`, converted to this crate's
//! axes by `codebrix_hmd_wmr::controller::config`); nothing here is per-model constant except
//! the ring frustum. On the first-generation controllers the ring carries 32 LEDs,
//! irregularly spaced (1.2 to 18.7 degrees apart around the ring, 45 to 59 mm from
//! its axis, staggered over about 16 mm along it: -9 to +7 mm in the calibration's native
//! Z); left and right are mirror images in X (read from the calibrations of the two
//! development controllers, which are the controller fixtures of `codebrix-hmd-wmr`'s
//! tests). The irregular spacing is what lets a few LEDs identify the ring's turn; even so
//! a fit turned by one or two spacings can match almost as many blobs (see
//! [`crate::search::ControllerPrior::rotation_sigma`]). LED numbers are indices into the
//! calibration's list.
//!
//! Visibility is modelled as the LED's normal facing the camera
//! ([`LedModel::facing`]) and, for LEDs that face the ring's axis, the ring's rim not
//! being in the way ([`LedModel::ring_hides`], ported from the reference, with the
//! reference's geometry: see [`RING_FRUSTUM`]). Nothing else is modelled. OBSERVED in
//! guided recordings with both controllers: LEDs 19, 20 and 31 of both rings are seen far
//! less often than this model predicts; they pulse with the rest, are not dimmer when
//! seen, stay unseen at every intensity and LED train type tried, and LED 19 is seen by
//! one camera only, mirrored between the hands. All three sit at the bottom of the ring
//! (native +Y, which is down; -Y in this crate's axes) with their normals pointing back
//! up across it. INFERRED from that: they are shaded by the controller's own body, not
//! driven differently (not confirmed; a recording with the bottom of a ring turned
//! squarely towards a camera would settle it). The model was left unchanged.

use glam::DVec3;
use codebrix_hmd_core::{ControllerCalibration, Hand, InertialSensorKind};

/// One LED of a constellation, in the controller frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelLed {
    /// Position, metres.
    pub position: DVec3,
    /// Unit vector of the direction it shines in most brightly.
    pub normal: DVec3,
}

/// A controller's LEDs, with what the search needs precomputed.
#[derive(Debug, Clone, PartialEq)]
pub struct LedModel {
    /// Which hand the controller is for.
    pub hand: Hand,
    /// The LEDs, in calibration order (the index is the LED's number).
    pub leds: Vec<ModelLed>,
    /// For every LED, the other LEDs nearest to it, nearest first.
    pub neighbours: Vec<Vec<usize>>,
    /// Position of the accelerometer in the controller frame, metres (the
    /// origin of the frame the fusion filter tracks).
    pub accelerometer: DVec3,
    /// Largest distance of an LED from the controller frame's origin.
    pub radius: f64,
    /// For every LED, whether it faces inwards (its normal points towards
    /// the constellation's centre line): such LEDs sit on the inside of the
    /// ring and are often hidden by its rim even when they face a camera.
    pub inward: Vec<bool>,
    /// For every LED, whether the ring's rim can hide it (a ring model, and the LED's
    /// normal, flattened onto the X-Y plane, points within 30 degrees of the direction
    /// from the LED to the controller frame's Z axis, which the reference takes as the
    /// ring's axis: the reference's rule; see [`LedModel::ring_hides`]).
    pub rim_shadowed: Vec<bool>,
}

/// The ring of the first-generation controllers as the reference gives it (from the
/// reference driver, Jan Schmidt's Monado branch: WMR_RING_HEIGHT, WMR_RING_TOP_RADIUS,
/// WMR_RING_BOTTOM_RADIUS): metres (height 21.9 mm, radius 56.4 mm at the end placed at
/// z = -height/2 in this crate's axes, 46.9 mm at the other end; the reference's WMR
/// axes have Y and Z the other way, and it places that end at its +height/2).
///
/// What the test of [`LedModel::ring_hides`] actually models differs from these
/// dimensions, exactly as in the reference: `conical_frustum_hit` puts the cone's apex
/// on the far side of the 56.4 mm end, so the surface it tests WIDENS from 56.4 mm to
/// about 65.9 mm over the height instead of narrowing to 46.9 mm (the third value only
/// sets the cone's slope). Kept as ported; see the function.
pub const RING_FRUSTUM: (f64, f64, f64) = (0.021_941_466, 0.112_778_873 / 2.0, 0.093_755_320 / 2.0);

/// How many nearest neighbours are kept per LED (8: as many as the deep search pairs
/// with each LED; see `crate::search::SearchDepth::Deep`).
pub const NEIGHBOURS: usize = 8;

impl LedModel {
    /// Builds the model from LED positions and normals (controller frame).
    pub fn new(hand: Hand, leds: Vec<ModelLed>, accelerometer: DVec3) -> Self {
        let neighbours = (0..leds.len())
            .map(|i| {
                let mut others: Vec<usize> = (0..leds.len()).filter(|&j| j != i).collect();
                others.sort_by(|&a, &b| {
                    let da = leds[a].position.distance(leds[i].position);
                    let db = leds[b].position.distance(leds[i].position);
                    da.total_cmp(&db)
                });
                others.truncate(NEIGHBOURS);
                others
            })
            .collect();
        let radius = leds.iter().map(|l| l.position.length()).fold(0.0, f64::max);
        // The centre line: through the centroid, along the direction the
        // LEDs spread least in (the ring's axis for a ring).
        let n = leds.len().max(1) as f64;
        let centroid = leds.iter().map(|l| l.position).sum::<DVec3>() / n;
        let axis = least_spread_direction(&leds, centroid);
        let inward = leds
            .iter()
            .map(|l| {
                let radial = (l.position - centroid) - axis * (l.position - centroid).dot(axis);
                l.normal.dot(radial) < 0.0
            })
            .collect();
        // The reference's test applies to the 32-LED rings only (recognised here by
        // at least 20 LEDs and a largest LED distance from the origin between 4 and
        // 8 cm: chosen bounds around the measured rings, about 6 cm).
        let ring = leds.len() >= 20 && (0.04..0.08).contains(&radius);
        let rim_shadowed = leds
            .iter()
            .map(|l| {
                let towards_axis = DVec3::new(-l.position.x, -l.position.y, 0.0).normalize_or_zero();
                let flat = DVec3::new(l.normal.x, l.normal.y, 0.0).normalize_or_zero();
                ring && towards_axis.dot(flat).clamp(-1.0, 1.0).acos() < 30f64.to_radians()
            })
            .collect();
        Self { hand, leds, neighbours, accelerometer, radius, inward, rim_shadowed }
    }

    /// Whether the ring's rim hides LED `index` from a viewpoint (controller frame):
    /// for an LED facing the ring's axis line ([`LedModel::rim_shadowed`]), whether the
    /// ray from it to the viewpoint meets the ring's frustum ([`RING_FRUSTUM`], with the
    /// reference's geometry described there). That the real rings hide these LEDs this
    /// way has not been measured.
    pub fn ring_hides(&self, index: usize, viewpoint: DVec3) -> bool {
        if !self.rim_shadowed[index] {
            return false;
        }
        let led = self.leds[index].position;
        let (h, r1, r2) = RING_FRUSTUM;
        conical_frustum_hit(led, (viewpoint - led).normalize_or_zero(), DVec3::new(0.0, 0.0, -h / 2.0), DVec3::Z, h, r1, r2)
    }

    /// Whether LED `index` can be seen from a viewpoint (controller frame): it faces it
    /// at least `min_facing` (cosine) and the ring does not hide it.
    pub fn visible(&self, index: usize, viewpoint: DVec3, min_facing: f64) -> bool {
        self.facing(index, viewpoint) >= min_facing && !self.ring_hides(index, viewpoint)
    }

    /// The model of a controller's calibration (LEDs and accelerometer
    /// position), for the given hand.
    pub fn from_calibration(hand: Hand, calibration: &ControllerCalibration) -> Self {
        let leds = calibration
            .leds
            .iter()
            .map(|l| ModelLed { position: l.position.as_dvec3(), normal: l.normal.as_dvec3().normalize_or_zero() })
            .collect();
        let accelerometer = calibration
            .inertial_sensor(InertialSensorKind::Accelerometer)
            .map_or(DVec3::ZERO, |s| s.pose.position.as_dvec3());
        Self::new(hand, leds, accelerometer)
    }

    /// The cosine of the angle between LED `index`'s normal and the
    /// direction from the LED to a viewpoint (both in the controller
    /// frame): 1 when it faces the viewpoint squarely, below 0 when it
    /// faces away.
    pub fn facing(&self, index: usize, viewpoint: DVec3) -> f64 {
        let led = &self.leds[index];
        (viewpoint - led.position).normalize_or_zero().dot(led.normal)
    }
}

/// Whether a ray (origin, unit direction) meets a conical frustum, ported line for line
/// from the reference's `conical_frustum_ray_intersect`: base centre `base`, unit axis
/// `axis`, height `h`, radius `r1` at the base and `r2 < r1` meant for the top.
///
/// What it computes, as the reference does: the cone of slope `k = (r1 - r2) / h`
/// whose circle of radius `r1` lies at `base`, with its apex at `base - axis * r1 / k`
/// (BEHIND the base), so its radius at height `u` along `axis` is `r1 + k u`: it widens
/// to `2 r1 - r2` at `u = h` rather than narrowing to `r2` (the reference's comment
/// says it "must shrink as it goes up"). The nearer of the two hits is taken if it is
/// in front of the origin, else the farther; the ray is counted as blocked only if that
/// one hit lies within `0..=h` along the axis.
fn conical_frustum_hit(origin: DVec3, dir: DVec3, base: DVec3, axis: DVec3, h: f64, r1: f64, r2: f64) -> bool {
    debug_assert!(r1 > r2);
    let k = (r1 - r2) / h;
    let k2 = k * k;
    let apex = base - axis * (r1 / k);
    let dp = origin - apex;
    let dv = dir.dot(axis);
    let pv = dp.dot(axis);
    let a = dir.dot(dir) - (1.0 + k2) * dv * dv;
    let b = 2.0 * (dir.dot(dp) - (1.0 + k2) * dv * pv);
    let c = dp.dot(dp) - (1.0 + k2) * pv * pv;
    let mut disc = b * b - 4.0 * a * c;
    if disc < -1e-6 {
        return false;
    }
    disc = disc.max(0.0);
    let s = disc.sqrt();
    let t0 = (-b - s) / (2.0 * a);
    let t1 = (-b + s) / (2.0 * a);
    let t = if t0 > 0.0 { t0 } else { t1 };
    if t.is_nan() || t < 0.0 {
        return false;
    }
    let u = (origin + dir * t - base).dot(axis);
    (0.0..=h).contains(&u)
}

/// The unit direction in which points spread least around `centre` (the
/// eigenvector of the smallest eigenvalue of their scatter matrix, by
/// power iteration on the shifted matrix).
fn least_spread_direction(leds: &[ModelLed], centre: DVec3) -> DVec3 {
    let mut m = glam::DMat3::ZERO;
    for l in leds {
        let d = l.position - centre;
        m += glam::DMat3::from_cols(d * d.x, d * d.y, d * d.z);
    }
    let shift = m.x_axis.x + m.y_axis.y + m.z_axis.z;
    let shifted = glam::DMat3::from_diagonal(DVec3::splat(shift)) - m;
    let mut v = DVec3::new(0.3, 0.5, 0.8).normalize();
    for _ in 0..200 {
        let next = shifted * v;
        if next.length() < 1e-15 {
            break;
        }
        v = next.normalize();
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ring_hides_inner_leds_seen_across_it() {
        let model = crate::sim::right_model();
        let shadowed = model.rim_shadowed.iter().filter(|s| **s).count();
        assert!((6..=20).contains(&shadowed), "{shadowed} LEDs can be shadowed");
        // Seen edge-on from the side, inner LEDs facing the camera across the ring are
        // hidden by the near rim; seen along the axis through the ring, not.
        let side = DVec3::new(0.0, 0.5, 0.0);
        let across: Vec<usize> = (0..model.leds.len()).filter(|&i| model.rim_shadowed[i] && model.facing(i, side) > 0.3).collect();
        assert!(!across.is_empty());
        assert!(across.iter().all(|&i| model.ring_hides(i, side)), "{across:?}");
        let along = DVec3::new(0.0, 0.0, 0.6);
        let open: Vec<usize> = (0..model.leds.len()).filter(|&i| model.rim_shadowed[i] && model.facing(i, along) > 0.3).collect();
        assert!(open.iter().filter(|&&i| !model.ring_hides(i, along)).count() * 2 >= open.len(), "{open:?}");
        assert!(!model.ring_hides(0, side) || model.rim_shadowed[0]);
    }

    #[test]
    fn neighbours_are_sorted_and_facing_works() {
        let leds = (0..6)
            .map(|i| {
                let a = i as f64 * std::f64::consts::TAU / 6.0;
                let p = DVec3::new(a.cos(), a.sin(), 0.0) * 0.05;
                ModelLed { position: p, normal: p.normalize() }
            })
            .collect();
        let model = LedModel::new(Hand::Left, leds, DVec3::new(0.0, -0.08, 0.0));
        assert_eq!(model.neighbours[0].len(), 5);
        let first = model.neighbours[0][0];
        assert!(first == 1 || first == 5);
        assert_eq!(model.neighbours[0][4], 3);
        assert!((model.radius - 0.05).abs() < 1e-12);
        assert!(model.facing(0, DVec3::new(1.0, 0.0, 0.0)) > 0.99);
        assert!(model.facing(3, DVec3::new(1.0, 0.0, 0.0)) < -0.99);
        assert!(model.inward.iter().all(|i| !i));
        let flipped = LedModel::new(
            Hand::Right,
            model.leds.iter().map(|l| ModelLed { position: l.position, normal: -l.normal }).collect(),
            DVec3::ZERO,
        );
        assert!(flipped.inward.iter().all(|i| *i));
    }
}
