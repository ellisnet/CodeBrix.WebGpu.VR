//! The rotation that best maps one set of directions onto another.
//!
//! Closed form after B. K. P. Horn, "Closed-form solution of absolute
//! orientation using unit quaternions", Journal of the Optical Society of
//! America A 4(4), 1987: the quaternion is the eigenvector of the largest
//! eigenvalue of a symmetric 4x4 matrix built from the correlation of the
//! two sets; the eigenvector is found with Jacobi rotations.

use glam::{DQuat, DVec3};

/// Eigen decomposition of a symmetric 4x4 matrix by cyclic Jacobi
/// rotations. Returns the eigenvalues and the eigenvectors, one per entry
/// in the same order: `vectors[k][i]` is component `i` of the eigenvector
/// of eigenvalue `k`.
pub fn symmetric_eigen4(mut a: [[f64; 4]; 4]) -> ([f64; 4], [[f64; 4]; 4]) {
    let mut v = [[0.0; 4]; 4];
    for (i, row) in v.iter_mut().enumerate() {
        row[i] = 1.0;
    }
    for _ in 0..50 {
        let off: f64 = (0..4)
            .flat_map(|i| (0..4).filter(move |&j| j != i).map(move |j| (i, j)))
            .map(|(i, j)| a[i][j] * a[i][j])
            .sum();
        if off < 1e-30 {
            break;
        }
        for p in 0..3 {
            for q in p + 1..4 {
                if a[p][q].abs() < 1e-300 {
                    continue;
                }
                let theta = (a[q][q] - a[p][p]) / (2.0 * a[p][q]);
                let sign = if theta >= 0.0 { 1.0 } else { -1.0 };
                let t = sign / (theta.abs() + (theta * theta + 1.0).sqrt());
                let c = 1.0 / (t * t + 1.0).sqrt();
                let s = t * c;
                for row in a.iter_mut() {
                    let akp = row[p];
                    let akq = row[q];
                    row[p] = c * akp - s * akq;
                    row[q] = s * akp + c * akq;
                }
                for k in 0..4 {
                    let apk = a[p][k];
                    let aqk = a[q][k];
                    a[p][k] = c * apk - s * aqk;
                    a[q][k] = s * apk + c * aqk;
                }
                for row in v.iter_mut() {
                    let vp = row[p];
                    let vq = row[q];
                    row[p] = c * vp - s * vq;
                    row[q] = s * vp + c * vq;
                }
            }
        }
    }
    let values = [a[0][0], a[1][1], a[2][2], a[3][3]];
    let mut vectors = [[0.0; 4]; 4];
    for (k, vector) in vectors.iter_mut().enumerate() {
        for (i, component) in vector.iter_mut().enumerate() {
            *component = v[i][k];
        }
    }
    (values, vectors)
}

/// The rotation `R` minimising `sum w |to - R from|^2`. `None` if there are
/// fewer than two pairs or they do not determine a rotation.
pub fn best_rotation(from: &[DVec3], to: &[DVec3], weights: Option<&[f64]>) -> Option<DQuat> {
    if from.len() != to.len() || from.len() < 2 {
        return None;
    }
    let mut s = [[0.0f64; 3]; 3];
    for (i, (f, t)) in from.iter().zip(to).enumerate() {
        let w = weights.map_or(1.0, |w| w[i]);
        let f = f.to_array();
        let t = t.to_array();
        for (a, row) in s.iter_mut().enumerate() {
            for (b, value) in row.iter_mut().enumerate() {
                *value += w * f[a] * t[b];
            }
        }
    }
    let [[sxx, sxy, sxz], [syx, syy, syz], [szx, szy, szz]] = s;
    let n = [
        [sxx + syy + szz, syz - szy, szx - sxz, sxy - syx],
        [syz - szy, sxx - syy - szz, sxy + syx, szx + sxz],
        [szx - sxz, sxy + syx, -sxx + syy - szz, syz + szy],
        [sxy - syx, szx + sxz, syz + szy, -sxx - syy + szz],
    ];
    let (values, vectors) = symmetric_eigen4(n);
    let best = (0..4).max_by(|&a, &b| values[a].total_cmp(&values[b]))?;
    let q = vectors[best];
    let quat = DQuat::from_xyzw(q[1], q[2], q[3], q[0]);
    let length = quat.length();
    (length.is_finite() && length > 0.5).then(|| quat / length)
}

/// [`best_rotation`] with outliers removed: pairs whose residual angle is
/// more than `factor` times the median (and more than `floor` radians) are
/// dropped and the rotation solved again; this is done three times, each time
/// judging every pair (dropped ones included) against the newest rotation.
/// Returns the rotation, the
/// inlier flags and the RMS residual angle of the inliers.
pub fn robust_rotation(
    from: &[DVec3],
    to: &[DVec3],
    factor: f64,
    floor: f64,
) -> Option<(DQuat, Vec<bool>, f64)> {
    let mut inliers = vec![true; from.len()];
    let mut rotation = best_rotation(from, to, None)?;
    for _ in 0..3 {
        let residuals: Vec<f64> = from
            .iter()
            .zip(to)
            .map(|(f, t)| (rotation * *f).angle_between(*t))
            .collect();
        let mut sorted: Vec<f64> = residuals.clone();
        sorted.sort_by(f64::total_cmp);
        let median = sorted[sorted.len() / 2];
        let limit = (median * factor).max(floor);
        for (flag, r) in inliers.iter_mut().zip(&residuals) {
            *flag = *r <= limit;
        }
        let (f, t): (Vec<DVec3>, Vec<DVec3>) = from
            .iter()
            .zip(to)
            .zip(&inliers)
            .filter(|(_, keep)| **keep)
            .map(|((f, t), _)| (*f, *t))
            .unzip();
        rotation = best_rotation(&f, &t, None)?;
    }
    let (sum, count) = from
        .iter()
        .zip(to)
        .zip(&inliers)
        .filter(|(_, keep)| **keep)
        .map(|((f, t), _)| (rotation * *f).angle_between(*t).powi(2))
        .fold((0.0, 0usize), |(s, n), r| (s + r, n + 1));
    Some((rotation, inliers, (sum / count.max(1) as f64).sqrt()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eigen_decomposition_reconstructs_the_matrix() {
        let m = [
            [4.0, 1.0, -2.0, 0.5],
            [1.0, 3.0, 0.0, 1.5],
            [-2.0, 0.0, 1.0, -1.0],
            [0.5, 1.5, -1.0, 2.0],
        ];
        let (values, vectors) = symmetric_eigen4(m);
        for k in 0..4 {
            for i in 0..4 {
                let mv: f64 = (0..4).map(|j| m[i][j] * vectors[k][j]).sum();
                assert!((mv - values[k] * vectors[k][i]).abs() < 1e-9);
            }
        }
    }

    #[test]
    fn recovers_a_rotation_despite_outliers() {
        let truth = DQuat::from_scaled_axis(DVec3::new(0.03, -0.02, 0.05));
        let mut from = Vec::new();
        let mut to = Vec::new();
        for i in 0..60 {
            let a = i as f64 * 0.37;
            let d = DVec3::new(a.sin() * 0.6, (a * 1.7).cos() * 0.4, -1.0).normalize();
            from.push(d);
            let mut t = truth * d;
            if i % 10 == 3 {
                // Outlier: a badly tracked feature.
                t = DQuat::from_rotation_y(0.1) * t;
            }
            to.push(t);
        }
        let plain = best_rotation(&from, &to, None).unwrap();
        assert!(plain.angle_between(truth) > 1e-3);
        let (robust, inliers, rms) = robust_rotation(&from, &to, 3.0, 1e-4).unwrap();
        assert!(robust.angle_between(truth) < 1e-9, "{}", robust.angle_between(truth));
        assert_eq!(inliers.iter().filter(|k| !**k).count(), 6);
        assert!(rms < 1e-6, "{rms}");
        assert!(best_rotation(&from[..1], &to[..1], None).is_none());
    }
}
