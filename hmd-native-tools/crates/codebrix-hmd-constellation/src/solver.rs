//! Pose from LED observations: a minimal two-point solver for a known
//! vertical direction, and a robust (Huber-weighted) Levenberg-Marquardt
//! refinement over any number of observations in any of the cameras, with an
//! optional rotation prior split into tilt and heading. The search that calls
//! them is [`crate::search`]; the P3P solver of the deep search is [`crate::p3p`].
//!
//! # Minimal solver
//!
//! The controller's motion sensor gives its tilt (the direction of gravity
//! in the controller frame) but not its heading, and the head tracker gives
//! the cameras' tilt. With the vertical known, a pose has four unknowns
//! (heading and position), and two LED observations fix it up to a twofold
//! ambiguity (the approach of Z. Kukelova, M. Bujnak and T. Pajdla,
//! "Closed-form solutions to the minimal absolute pose problems with known
//! vertical direction", ACCV 2010; the elimination used here was written for
//! this project, see [`two_point_known_vertical`]). Both solutions are kept; the search
//! ([`crate::search`]) scores each against all the blobs.
//!
//! The camera's tilt comes from the head tracker's orientation (world from head) and
//! the camera's pose in the head ([`crate::rig`]); the controller's from its motion
//! sensor's orientation filter. An error in either tilts the solution: the refinement's
//! tilt prior ([`RotationPrior::sigma_tilt`]) lets the LEDs correct a few degrees.

use glam::{DQuat, DVec2, DVec3};

use crate::geometry::{Isometry, Matrix, exp_so3, log_so3};
use crate::model::LedModel;
use crate::rig::CameraRig;

/// Solves `lambda_i * d_i = Ry(psi) * y_i + t` for the heading `psi`
/// (rotation about +Y), the depths `lambda_i > 0` and the translation `t`.
///
/// `d1`, `d2` are unit bearings in a gravity-aligned frame (+Y up) centred
/// at the camera; `y1`, `y2` are two points of the object, rotated by the
/// object's orientation with an arbitrary heading. Returns up to two
/// solutions `(psi, t)`.
///
/// Since `Ry` keeps the vertical component and the horizontal length of
/// `D = y1 - y2`, the difference `lambda1 d1 - lambda2 d2` must have the
/// vertical component of `D` (linear in the depths) and its length (a
/// quadratic): one depth follows from the other, which solves a quadratic.
/// The heading is the angle between the horizontal parts.
pub fn two_point_known_vertical(d1: DVec3, d2: DVec3, y1: DVec3, y2: DVec3) -> Vec<(f64, DVec3)> {
    let d = y1 - y2;
    let length2 = d.length_squared();
    let c = d1.dot(d2);
    let mut depths: Vec<(f64, f64)> = Vec::with_capacity(2);
    let roots = |qa: f64, qb: f64, qc: f64| -> Vec<f64> {
        if qa.abs() < 1e-12 {
            return if qb.abs() > 1e-12 { vec![-qc / qb] } else { Vec::new() };
        }
        let disc = qb * qb - 4.0 * qa * qc;
        if disc < 0.0 {
            // Allow a slightly negative discriminant (noise): one double root.
            if disc > -1e-12 * qb.abs().max(1.0) {
                return vec![-qb / (2.0 * qa)];
            }
            return Vec::new();
        }
        let s = disc.sqrt();
        vec![(-qb + s) / (2.0 * qa), (-qb - s) / (2.0 * qa)]
    };
    if d1.y.abs().max(d2.y.abs()) < 1e-9 {
        return Vec::new();
    }
    if d1.y.abs() >= d2.y.abs() {
        // lambda1 = a + b lambda2.
        let (a, b) = (d.y / d1.y, d2.y / d1.y);
        for l2 in roots(b * b - 2.0 * b * c + 1.0, 2.0 * a * b - 2.0 * a * c, a * a - length2) {
            depths.push((a + b * l2, l2));
        }
    } else {
        // lambda2 = a + b lambda1.
        let (a, b) = (-d.y / d2.y, d1.y / d2.y);
        for l1 in roots(1.0 - 2.0 * b * c + b * b, 2.0 * a * b - 2.0 * a * c, a * a - length2) {
            depths.push((l1, a + b * l1));
        }
    }
    let horizontal = (d.x * d.x + d.z * d.z).sqrt();
    if horizontal < 1e-9 {
        return Vec::new();
    }
    depths
        .into_iter()
        .filter(|&(l1, l2)| l1 > 0.0 && l2 > 0.0)
        .map(|(l1, l2)| {
            let e = d1 * l1 - d2 * l2;
            let psi = (d.z * e.x - d.x * e.z).atan2(d.x * e.x + d.z * e.z);
            let t = d1 * l1 - DQuat::from_rotation_y(psi) * y1;
            (psi, t)
        })
        .collect()
}

/// One LED observed in one camera.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Correspondence {
    /// Rig camera index.
    pub camera: usize,
    /// LED index in the model.
    pub led: usize,
    /// Where it was seen, pixels.
    pub pixel: DVec2,
    /// Standard deviation of the pixel position, pixels.
    pub sigma: f64,
}

/// A prior on the controller's rotation (head frame), split into tilt and
/// heading about the vertical.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RotationPrior {
    /// The expected head-from-controller rotation.
    pub rotation: DQuat,
    /// Up (against gravity) in the head frame.
    pub up: DVec3,
    /// Standard deviation of the tilt, radians.
    pub sigma_tilt: f64,
    /// Standard deviation of the heading, radians (`INFINITY`: unknown).
    pub sigma_heading: f64,
}

/// What [`refine_pose`] found.
#[derive(Debug, Clone, PartialEq)]
pub struct Refined {
    /// Head-from-controller pose.
    pub pose: Isometry,
    /// Covariance of the pose error: rotation vector (head frame, applied
    /// on the left) then translation (head frame); 6 x 6.
    pub covariance: Matrix,
    /// Root mean square reprojection error over the observations, pixels.
    pub rms_px: f64,
    /// Reprojection error of every observation, pixels (`INFINITY` when it
    /// does not project).
    pub errors_px: Vec<f64>,
}

/// Pixel of model LED `led` for a head-from-controller pose in rig camera
/// `camera`.
pub fn project_led(rig: &CameraRig, model: &LedModel, pose: &Isometry, camera: usize, led: usize) -> Option<DVec2> {
    let cam = &rig.cameras[camera];
    let p_head = pose.transform_point(model.leds[led].position);
    cam.project(cam.head_from_camera.inverse().transform_point(p_head))
}

fn residuals(
    rig: &CameraRig,
    model: &LedModel,
    observations: &[Correspondence],
    prior: Option<&RotationPrior>,
    pose: &Isometry,
    huber_k: f64,
    out: &mut Vec<f64>,
) -> bool {
    out.clear();
    let cameras_from_head: Vec<Isometry> = rig.cameras.iter().map(|c| c.head_from_camera.inverse()).collect();
    for o in observations {
        let cam = &rig.cameras[o.camera];
        let p = cameras_from_head[o.camera].transform_point(pose.transform_point(model.leds[o.led].position));
        let Some(pixel) = cam.project(p) else { return false };
        let r = (pixel - o.pixel) / o.sigma;
        let norm = r.length();
        let w = if norm > huber_k { (huber_k / norm).sqrt() } else { 1.0 };
        out.push(r.x * w);
        out.push(r.y * w);
    }
    if let Some(prior) = prior {
        let e = log_so3(pose.rotation * prior.rotation.inverse());
        let heading = e.dot(prior.up);
        let tilt = e - prior.up * heading;
        out.extend([tilt.x / prior.sigma_tilt, tilt.y / prior.sigma_tilt, tilt.z / prior.sigma_tilt]);
        if prior.sigma_heading.is_finite() {
            out.push(heading / prior.sigma_heading);
        }
    }
    true
}

fn perturbed(pose: &Isometry, delta: &[f64]) -> Isometry {
    Isometry {
        rotation: (exp_so3(DVec3::new(delta[0], delta[1], delta[2])) * pose.rotation).normalize(),
        translation: pose.translation + DVec3::new(delta[3], delta[4], delta[5]),
    }
}

/// Refines a head-from-controller pose by robust (Huber) Levenberg-Marquardt
/// on the reprojection errors, with an optional rotation prior. Returns
/// `None` if an observation stops projecting during the iterations or the
/// normal equations are singular (too few observations and no prior).
///
/// The residuals are whitened by each observation's `sigma` (Huber threshold 2.5
/// sigma, chosen), so the returned covariance, the inverse of `J^T J` (the numerical
/// Jacobian of the last iteration, at or one small step before the result, with the
/// Huber weights and the prior's rows), is in those units; callers scale it by the
/// observed error ([`crate::search`]). Rotation steps are rotation vectors in the head
/// frame applied on the left, as in the covariance.
pub fn refine_pose(
    rig: &CameraRig,
    model: &LedModel,
    observations: &[Correspondence],
    prior: Option<&RotationPrior>,
    initial: Isometry,
    iterations: usize,
) -> Option<Refined> {
    const HUBER_K: f64 = 2.5;
    let mut pose = initial;
    let mut r = Vec::new();
    if !residuals(rig, model, observations, prior, &pose, HUBER_K, &mut r) {
        return None;
    }
    let mut cost: f64 = r.iter().map(|v| v * v).sum();
    let mut lambda = 1e-3;
    let mut r_plus = Vec::new();
    let mut r_minus = Vec::new();
    let mut jacobian = Matrix::zeros(r.len(), 6);
    for _ in 0..iterations {
        // Numerical Jacobian (central differences).
        let m = r.len();
        jacobian = Matrix::zeros(m, 6);
        for k in 0..6 {
            // Radians for the rotation, metres for the translation.
            let step = 1e-6;
            let mut delta = [0.0; 6];
            delta[k] = step;
            let ok_plus = residuals(rig, model, observations, prior, &perturbed(&pose, &delta), HUBER_K, &mut r_plus);
            delta[k] = -step;
            let ok_minus = residuals(rig, model, observations, prior, &perturbed(&pose, &delta), HUBER_K, &mut r_minus);
            if !ok_plus || !ok_minus || r_plus.len() != m || r_minus.len() != m {
                return None;
            }
            for i in 0..m {
                jacobian.set(i, k, (r_plus[i] - r_minus[i]) / (2.0 * step));
            }
        }
        let jt = jacobian.transpose();
        let h = jt.mul(&jacobian);
        let g = jt.mul_vec(&r);
        let mut improved = false;
        for _ in 0..8 {
            let mut damped = h.clone();
            for i in 0..6 {
                damped.add_at(i, i, lambda * h.get(i, i).max(1e-9));
            }
            let Some(step) = damped.solve_spd(&g.iter().map(|v| -v).collect::<Vec<_>>()) else {
                lambda *= 10.0;
                continue;
            };
            let candidate = perturbed(&pose, &step);
            if residuals(rig, model, observations, prior, &candidate, HUBER_K, &mut r_plus) {
                let new_cost: f64 = r_plus.iter().map(|v| v * v).sum();
                if new_cost <= cost {
                    let small = step.iter().map(|v| v * v).sum::<f64>().sqrt() < 1e-9;
                    pose = candidate;
                    std::mem::swap(&mut r, &mut r_plus);
                    cost = new_cost;
                    lambda = (lambda * 0.3).max(1e-7);
                    improved = !small;
                    break;
                }
            }
            lambda *= 10.0;
        }
        if !improved {
            break;
        }
    }
    let h = jacobian.transpose().mul(&jacobian);
    let covariance = h.inverse_spd()?;
    // Unweighted pixel errors.
    let cameras_from_head: Vec<Isometry> = rig.cameras.iter().map(|c| c.head_from_camera.inverse()).collect();
    let errors_px: Vec<f64> = observations
        .iter()
        .map(|o| {
            let p = cameras_from_head[o.camera].transform_point(pose.transform_point(model.leds[o.led].position));
            rig.cameras[o.camera].project(p).map_or(f64::INFINITY, |px| (px - o.pixel).length())
        })
        .collect();
    let finite: Vec<f64> = errors_px.iter().copied().filter(|e| e.is_finite()).collect();
    let rms_px = if finite.is_empty() { f64::INFINITY } else { (finite.iter().map(|e| e * e).sum::<f64>() / finite.len() as f64).sqrt() };
    Some(Refined { pose, covariance, rms_px, errors_px })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_points_with_known_vertical_give_the_pose() {
        // A camera-centred, gravity-aligned frame; an object turned by 0.7
        // rad about +Y after an arbitrary tilt, 0.5 m away.
        let tilt = DQuat::from_rotation_x(0.3) * DQuat::from_rotation_z(-0.2);
        let psi_true = 0.7;
        let t_true = DVec3::new(0.1, -0.05, -0.5);
        let x1 = DVec3::new(0.03, 0.01, 0.0);
        let x2 = DVec3::new(-0.02, 0.04, 0.01);
        let (y1, y2) = (tilt * x1, tilt * x2);
        let p1 = DQuat::from_rotation_y(psi_true) * y1 + t_true;
        let p2 = DQuat::from_rotation_y(psi_true) * y2 + t_true;
        let solutions = two_point_known_vertical(p1.normalize(), p2.normalize(), y1, y2);
        assert!(!solutions.is_empty());
        let best = solutions
            .iter()
            .map(|(psi, t)| ((psi - psi_true).abs(), (*t - t_true).length()))
            .fold((f64::INFINITY, f64::INFINITY), |a, b| if b.1 < a.1 { b } else { a });
        assert!(best.0 < 1e-9 && best.1 < 1e-9, "{solutions:?}");
    }
}
