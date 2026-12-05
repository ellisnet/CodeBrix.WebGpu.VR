//! Feature measurements: triangulation from several views, and the
//! linearised measurement of a feature's observations in the clones'
//! poses (A. I. Mourikis and S. I. Roumeliotis, "A multi-state constraint
//! Kalman filter for vision-aided inertial navigation", ICRA 2007).
//!
//! # Measurement model
//!
//! An observation is a unit ray `b` in a camera's frame (from the lens
//! model). The prediction for a point `f` (world) seen from clone `k`
//! through camera `c` is the unit vector `u = p / |p|` with
//! `p = R_ci^T (R_k^T (f - p_k) - t_ci)`; the residual is the 2-vector of
//! the components of `-u` in an orthonormal basis `B` of the plane
//! perpendicular to `b` (the tangent plane of the unit sphere at `b`), which
//! is the angular error and works for any field of view, unlike
//! normalised image coordinates. Each residual is divided by its standard
//! deviation (pixel noise divided by the lens' pixels per radian there), so
//! the noise is white with unit variance.
//!
//! Here `R_k`, `p_k` are clone `k`'s body orientation (body to world) and
//! position, and `R_ci`, `t_ci` camera `c`'s rotation (camera to body) and
//! centre in the body frame ([`crate::rig::RigCamera`]). With the
//! world-frame orientation error (true `R_k` = `exp(dtheta)` times the
//! estimate), the
//! Jacobians of `p` are `R_ci^T R_k^T [f - p_k]x` for `dtheta`, `-R_ci^T
//! R_k^T` for `dp_k` and `R_ci^T R_k^T` for the point; the lever `f - p_k`
//! of the first uses the first estimates (see [`crate::filter`]). The time
//! offset has no column here: each clone already stands for the pose at
//! the true exposure time, its correlation with `t_d` set when it was made
//! ([`Filter::add_clone`]).
//!
//! The tracker (`vio.rs`) triangulates a feature with [`triangulate`],
//! linearises it with [`linearise`], removes the point's own error by the
//! null-space projection ([`crate::linalg::nullspace_project`]) and gates
//! the rest; long tracks become landmarks, whose observations are then
//! linearised against the landmark's state columns instead.

use glam::{DMat3, DVec3};

use crate::filter::Filter;
use crate::geometry::{skew, tangent_basis};
use crate::linalg::Mat;
use crate::rig::Rig;

/// One observation of a feature.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Observation {
    /// The clone (camera exposure) it was made in.
    pub clone: u64,
    /// Rig camera index.
    pub camera: usize,
    /// Unit ray in the camera's frame.
    pub bearing: DVec3,
    /// Standard deviation of the direction, radians.
    pub sigma: f64,
}

/// A camera's world pose: rotation (camera to world) and centre.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraPose {
    /// Camera to world rotation.
    pub rotation: DMat3,
    /// Optical centre in the world.
    pub centre: DVec3,
}

/// The world pose of camera `camera` at clone index `clone` (position in
/// the filter's clone list).
pub fn camera_pose(filter: &Filter, rig: &Rig, clone: usize, camera: usize) -> CameraPose {
    let c = &filter.clones[clone];
    let r = glam::DMat3::from_quat(c.orientation);
    let cam = &rig.cameras[camera];
    CameraPose {
        rotation: r * cam.body_from_camera,
        centre: c.position + r * cam.position_in_body,
    }
}

/// Settings of triangulation. The defaults are chosen (see
/// [`crate::VioConfig`]); none is derived from a measurement.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TriangulationConfig {
    /// Nearest accepted point, metres from every camera.
    pub min_depth: f64,
    /// Farthest accepted point, metres.
    pub max_depth: f64,
    /// Smallest largest angle between two of the viewing rays at the
    /// point, radians: below it the depth is too poorly determined. (Before
    /// the refinement, the observed rays themselves must already span half
    /// of it.)
    pub min_parallax: f64,
    /// Largest accepted root-mean-square normalised residual (per residual
    /// component, in standard deviations of the observation noise).
    pub max_rms: f64,
}

impl Default for TriangulationConfig {
    fn default() -> Self {
        Self {
            min_depth: 0.15,
            max_depth: 40.0,
            min_parallax: 0.6f64.to_radians(),
            max_rms: 2.5,
        }
    }
}

/// Why a triangulation failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriangulationFailure {
    /// Fewer than two distinct viewpoints.
    TooFewViews,
    /// The rays are almost parallel.
    LowParallax,
    /// The point lies behind a camera, too close or too far.
    BadDepth,
    /// The observations do not agree with one point.
    LargeResidual,
}

/// Triangulates a point from observations made from the given camera
/// poses (one per observation): a linear least-squares start (the point
/// nearest to all rays), refined by damped Gauss-Newton
/// (Levenberg-Marquardt, at most 12 steps) in inverse-depth form anchored
/// at the first observation, minimising the whitened angular residuals.
pub fn triangulate(
    observations: &[Observation],
    poses: &[CameraPose],
    config: &TriangulationConfig,
) -> Result<DVec3, TriangulationFailure> {
    assert_eq!(observations.len(), poses.len());
    if observations.len() < 2 {
        return Err(TriangulationFailure::TooFewViews);
    }
    // Linear start: minimise sum |(I - d d^T)(x - c)|^2.
    let mut a = DMat3::ZERO;
    let mut b = DVec3::ZERO;
    let mut dirs = Vec::with_capacity(observations.len());
    for (o, p) in observations.iter().zip(poses) {
        let d = p.rotation * o.bearing;
        dirs.push(d);
        let m = DMat3::IDENTITY - outer(d, d);
        a += m;
        b += m * p.centre;
    }
    // The largest angle between any two rays bounds how well depth is
    // determined.
    let mut max_angle = 0.0f64;
    for i in 0..dirs.len() {
        for j in i + 1..dirs.len() {
            max_angle = max_angle.max(dirs[i].angle_between(dirs[j]));
        }
    }
    if max_angle < config.min_parallax * 0.5 {
        return Err(TriangulationFailure::LowParallax);
    }
    if a.determinant().abs() < 1e-9 {
        return Err(TriangulationFailure::LowParallax);
    }
    let x0 = a.inverse() * b;
    // Inverse-depth parameters relative to the anchor (first observation).
    let anchor = poses[0];
    let anchor_t = anchor.rotation.transpose();
    let in_anchor = anchor_t * (x0 - anchor.centre);
    let depth0 = in_anchor.length();
    if !(depth0.is_finite() && depth0 > 1e-3) || in_anchor.dot(observations[0].bearing) <= 0.0 {
        return Err(TriangulationFailure::BadDepth);
    }
    let base = observations[0].bearing;
    let (e1, e2) = tangent_basis(base);
    // p_anchor(alpha, beta, rho) = (base + alpha e1 + beta e2) / rho
    let dir0 = in_anchor / depth0;
    let scale = 1.0 / dir0.dot(base);
    let mut alpha = dir0.dot(e1) * scale;
    let mut beta = dir0.dot(e2) * scale;
    let mut rho = 1.0 / (depth0 / scale);
    // Relative poses: camera j from anchor.
    let rel: Vec<(DMat3, DVec3)> = poses
        .iter()
        .map(|p| {
            let rt = p.rotation.transpose();
            (rt * anchor.rotation, rt * (anchor.centre - p.centre))
        })
        .collect();
    let residuals = |alpha: f64, beta: f64, rho: f64, jac: Option<&mut Vec<[f64; 4]>>| -> f64 {
        let q = base + alpha * e1 + beta * e2;
        let mut cost = 0.0;
        let mut rows = Vec::new();
        for (o, (r, t)) in observations.iter().zip(&rel) {
            // Scaled by rho: p_j * rho = r q + rho t (same direction).
            let p = *r * q + rho * *t;
            let n = p.length();
            let u = p / n;
            let (b1, b2) = tangent_basis(o.bearing);
            let res = [-(b1.dot(u)) / o.sigma, -(b2.dot(u)) / o.sigma];
            cost += res[0] * res[0] + res[1] * res[1];
            if jac.is_some() {
                // d u / d p = (I - u u^T) / n
                let proj = |v: DVec3| (v - u * u.dot(v)) / n;
                let dalpha = proj(*r * e1);
                let dbeta = proj(*r * e2);
                let drho = proj(*t);
                for (k, bk) in [b1, b2].iter().enumerate() {
                    rows.push([
                        bk.dot(dalpha) / o.sigma,
                        bk.dot(dbeta) / o.sigma,
                        bk.dot(drho) / o.sigma,
                        res[k],
                    ]);
                }
            }
        }
        if let Some(j) = jac {
            *j = rows;
        }
        cost
    };
    let mut rows = Vec::new();
    let mut cost = residuals(alpha, beta, rho, Some(&mut rows));
    let mut lambda = 1e-3;
    for _ in 0..12 {
        // Levenberg-Marquardt step. The rows hold J, the derivative of the
        // prediction B^T u, and the residual res = -B^T u; so d res / dx =
        // -J, |res - J dx|^2 is minimised, and the step solves
        // (J^T J + lambda diag) dx = J^T res.
        let mut h = [[0.0f64; 3]; 3];
        let mut g = [0.0f64; 3];
        for row in &rows {
            for i in 0..3 {
                g[i] += row[i] * row[3];
                for j in 0..3 {
                    h[i][j] += row[i] * row[j];
                }
            }
        }
        let mut hm = DMat3::from_cols_array_2d(&h);
        for i in 0..3 {
            let d = hm.col(i)[i];
            hm.col_mut(i)[i] = d * (1.0 + lambda);
        }
        if hm.determinant().abs() < 1e-300 {
            break;
        }
        let step = hm.inverse() * DVec3::from_array(g);
        let (na, nb, nr) = (alpha + step.x, beta + step.y, rho + step.z);
        let mut new_rows = Vec::new();
        let new_cost = residuals(na, nb, nr, Some(&mut new_rows));
        if new_cost < cost {
            alpha = na;
            beta = nb;
            rho = nr;
            rows = new_rows;
            let converged = (cost - new_cost) < 1e-10 * cost.max(1e-12) || step.length() < 1e-9;
            cost = new_cost;
            lambda = (lambda * 0.1).max(1e-9);
            if converged {
                break;
            }
        } else {
            lambda *= 10.0;
            if lambda > 1e6 {
                break;
            }
        }
    }
    if rho.is_nan() || rho <= 0.0 {
        return Err(TriangulationFailure::BadDepth);
    }
    let point = anchor.rotation * ((base + alpha * e1 + beta * e2) / rho) + anchor.centre;
    let mut max_parallax = 0.0f64;
    let rays: Vec<DVec3> = poses.iter().map(|p| (point - p.centre).normalize()).collect();
    for (o, p) in observations.iter().zip(poses) {
        let local = p.rotation.transpose() * (point - p.centre);
        let depth = local.length();
        if local.dot(o.bearing) <= 0.0 || depth < config.min_depth || depth > config.max_depth {
            return Err(TriangulationFailure::BadDepth);
        }
    }
    for i in 0..rays.len() {
        for j in i + 1..rays.len() {
            max_parallax = max_parallax.max(rays[i].angle_between(rays[j]));
        }
    }
    if max_parallax < config.min_parallax {
        return Err(TriangulationFailure::LowParallax);
    }
    let rms = (cost / (2 * observations.len()) as f64).sqrt();
    if rms.is_nan() || rms > config.max_rms {
        return Err(TriangulationFailure::LargeResidual);
    }
    Ok(point)
}

#[inline]
fn outer(a: DVec3, b: DVec3) -> DMat3 {
    DMat3::from_cols(a * b.x, a * b.y, a * b.z)
}

/// The linearised, whitened measurement of a point's observations.
#[derive(Debug, Clone)]
pub struct FeatureSystem {
    /// Jacobian with respect to the state columns `cols` (2 rows per
    /// observation).
    pub hx: Mat,
    /// State indices of `hx`'s columns.
    pub cols: Vec<usize>,
    /// Jacobian with respect to the point's position.
    pub hf: Mat,
    /// Residuals.
    pub r: Vec<f64>,
}

/// Linearises the observations of a point at `point` (world). Clones are
/// looked up by identifier; observations of clones no longer in the state
/// are skipped. `landmark` is the point's landmark index if it is in the
/// state: its columns are then part of `cols` and `hf` is empty.
pub fn linearise(
    filter: &Filter,
    rig: &Rig,
    observations: &[Observation],
    point: DVec3,
    landmark: Option<usize>,
) -> FeatureSystem {
    let mut clone_list: Vec<usize> = observations
        .iter()
        .filter_map(|o| filter.clone_position(o.clone))
        .collect();
    clone_list.sort_unstable();
    clone_list.dedup();
    let mut cols = Vec::with_capacity(6 * clone_list.len() + 3);
    for &c in &clone_list {
        let base = filter.clone_index(c);
        cols.extend(base..base + 6);
    }
    let landmark_col = landmark.map(|j| {
        let at = cols.len();
        let base = filter.landmark_index(j);
        cols.extend(base..base + 3);
        at
    });
    let used: Vec<(usize, &Observation)> = observations
        .iter()
        .filter_map(|o| filter.clone_position(o.clone).map(|c| (c, o)))
        .collect();
    let m = 2 * used.len();
    let mut hx = Mat::zeros(m, cols.len());
    let mut hf = Mat::zeros(m, 3);
    let mut r = vec![0.0; m];
    let point_fej = landmark.map_or(point, |j| {
        if filter.fej {
            filter.landmarks[j].position_fej
        } else {
            point
        }
    });
    for (row, (clone, o)) in used.iter().enumerate() {
        let c = &filter.clones[*clone];
        let rk = DMat3::from_quat(c.orientation);
        let cam = &rig.cameras[o.camera];
        let r_ci_t = cam.body_from_camera.transpose();
        let p_body = rk.transpose() * (point - c.position);
        let p = r_ci_t * (p_body - cam.position_in_body);
        let n = p.length();
        let u = p / n;
        let (b1, b2) = tangent_basis(o.bearing);
        // The orientation Jacobian's lever arm from the first estimates
        // (the clone's position when it was made, the landmark's when it
        // entered the state; see `crate::filter`), the residual from the
        // current estimates.
        let lever = if filter.fej {
            point_fej - c.position_fej
        } else {
            point - c.position
        };
        // d p / d theta_k, d p / d p_k, d p / d f.
        let rt = r_ci_t * rk.transpose();
        let d_theta = rt * skew(lever);
        let d_pos = -rt;
        let d_f = rt;
        let col_base = clone_list.binary_search(clone).expect("listed") * 6;
        for (k, bk) in [b1, b2].iter().enumerate() {
            let i = 2 * row + k;
            // d h / d p = B^T (I - u u^T) / n, as a row.
            let g = (*bk - u * u.dot(*bk)) / n / o.sigma;
            let gt = g; // row vector
            let row_theta = d_theta.transpose() * gt;
            let row_pos = d_pos.transpose() * gt;
            let row_f = d_f.transpose() * gt;
            hx.set_row3(i, col_base, row_theta);
            hx.set_row3(i, col_base + 3, row_pos);
            match landmark_col {
                Some(lc) => hx.set_row3(i, lc, row_f),
                None => hf.set_row3(i, 0, row_f),
            }
            r[i] = -bk.dot(u) / o.sigma;
        }
    }
    FeatureSystem { hx, cols, hf, r }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pose(yaw: f64, centre: DVec3) -> CameraPose {
        CameraPose {
            rotation: DMat3::from_rotation_y(yaw),
            centre,
        }
    }

    #[test]
    fn triangulation_recovers_a_point() {
        let point = DVec3::new(0.3, -0.2, -2.5);
        let poses = [
            pose(0.0, DVec3::ZERO),
            pose(0.1, DVec3::new(0.1, 0.0, 0.0)),
            pose(-0.05, DVec3::new(0.2, 0.05, 0.02)),
        ];
        let obs: Vec<Observation> = poses
            .iter()
            .map(|p| Observation {
                clone: 0,
                camera: 0,
                bearing: (p.rotation.transpose() * (point - p.centre)).normalize(),
                sigma: 0.003,
            })
            .collect();
        let found = triangulate(&obs, &poses, &TriangulationConfig::default()).unwrap();
        assert!((found - point).length() < 1e-6, "{found}");
        // One view only, and parallel rays.
        assert_eq!(triangulate(&obs[..1], &poses[..1], &TriangulationConfig::default()), Err(TriangulationFailure::TooFewViews));
        let same = [poses[0], pose(0.0, DVec3::new(0.0001, 0.0, 0.0))];
        // (The rays from almost the same place meet far away, or not at
        // all.)
        assert!(matches!(
            triangulate(&obs[..2], &same, &TriangulationConfig::default()),
            Err(TriangulationFailure::LowParallax | TriangulationFailure::BadDepth)
        ));
    }

    #[test]
    fn triangulation_with_noise_is_close() {
        let point = DVec3::new(-0.5, 0.4, -3.0);
        let mut obs = Vec::new();
        let mut poses = Vec::new();
        for i in 0..8 {
            let p = pose(0.02 * i as f64, DVec3::new(0.03 * i as f64, 0.01 * (i % 3) as f64, 0.0));
            let mut b = (p.rotation.transpose() * (point - p.centre)).normalize();
            let (e1, e2) = tangent_basis(b);
            let wobble = ((i * 7919) % 13) as f64 / 13.0 - 0.5;
            b = (b + 0.002 * wobble * e1 - 0.002 * wobble * e2).normalize();
            obs.push(Observation { clone: i as u64, camera: 0, bearing: b, sigma: 0.002 });
            poses.push(p);
        }
        let found = triangulate(&obs, &poses, &TriangulationConfig::default()).unwrap();
        assert!((found - point).length() < 0.3, "{found}");
    }
}
