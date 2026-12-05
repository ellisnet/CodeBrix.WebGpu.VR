//! The time offset between a controller's motion samples and the camera
//! frames, from the data: the rotation between two optical poses a few
//! frames apart must equal the gyroscope's rotation over the same
//! interval, which holds only at the right offset.
//!
//! The controllers' samples reach the headset clock through Bluetooth and a
//! clock estimate (the lower envelope of host read time minus controller time), so a
//! constant offset remains; its default and how it was found are on
//! `ControllerPositionConfig::time_offset_ns` in `codebrix-hmd-tracking`, which also runs
//! this estimator online when asked to, and `hmd-tool controller-track` runs it offline.
//!
//! The optical orientations are world-from-controller rotations at their frame sets'
//! exposure times (headset motion sensor clock); the rotation between two of them, in
//! the controller frame (`a⁻¹ b`), is compared with the gyroscope readings summed over
//! the same interval (a plain sum of rotation vectors: a first-order approximation,
//! close while the axis of rotation changes little within a pair; both callers pair
//! orientations 100 to 300 ms apart).
//! The sign: [`OffsetEstimate::offset_ns`] is ADDED to the mapped gyroscope times; a
//! negative value means the samples' mapped times were too late.

use glam::{DQuat, DVec3};

use crate::geometry::log_so3;

/// An orientation measured optically, world from controller, at a time on
/// the headset clock.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrientationSample {
    /// Time, nanoseconds.
    pub time_ns: i64,
    /// World-from-controller rotation.
    pub orientation: DQuat,
}

/// A gyroscope reading (controller frame, rad/s) at its mapped time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GyroSample {
    /// Time, nanoseconds (the controller's time mapped to the headset
    /// clock, before the correction found here).
    pub time_ns: i64,
    /// Angular velocity, rad/s.
    pub gyro: DVec3,
}

/// The estimate.
#[derive(Debug, Clone, PartialEq)]
pub struct OffsetEstimate {
    /// The correction to add to the mapped gyroscope times, nanoseconds.
    pub offset_ns: i64,
    /// Pairs of optical orientations used.
    pub pairs: usize,
    /// Root mean square misfit per pair at the best offset, radians.
    pub rms_at_best: f64,
    /// The same at zero offset.
    pub rms_at_zero: f64,
    /// The cost curve: (offset, root mean square misfit).
    pub curve: Vec<(i64, f64)>,
}

/// The rotation vector integrated from the gyroscope over the mapped
/// interval `[a, b]` (each sample holds from halfway to the previous one to
/// halfway to the next, so the readings are not delayed by half a period).
fn integrate(gyro: &[GyroSample], a: i64, b: i64) -> Option<DVec3> {
    if gyro.len() < 3 || a < gyro[0].time_ns || b > gyro[gyro.len() - 1].time_ns {
        return None;
    }
    let mut k = gyro.partition_point(|s| s.time_ns < a).saturating_sub(1).max(1);
    let mut total = DVec3::ZERO;
    while k + 1 < gyro.len() {
        let lo = (gyro[k - 1].time_ns + gyro[k].time_ns) / 2;
        let hi = (gyro[k].time_ns + gyro[k + 1].time_ns) / 2;
        let (lo, hi) = (lo.max(a), hi.min(b));
        if hi > lo {
            total += gyro[k].gyro * ((hi - lo) as f64 * 1e-9);
        }
        if (gyro[k].time_ns + gyro[k + 1].time_ns) / 2 >= b {
            break;
        }
        k += 1;
    }
    Some(total)
}

/// Searches offsets from `-range_ns` to `range_ns` in steps of `step_ns`
/// and refines the best by a parabola. Uses pairs of optical orientations
/// between `gaps.0` and `gaps.1` nanoseconds apart that turned by at least
/// `min_rotation` radians (at most one pair per optical sample: the first later
/// one at least `gaps.0` away). `None` with fewer than 10 such pairs.
pub fn estimate_time_offset(
    optical: &[OrientationSample],
    gyro: &[GyroSample],
    range_ns: i64,
    step_ns: i64,
    gaps: (i64, i64),
    min_rotation: f64,
) -> Option<OffsetEstimate> {
    let mut pairs = Vec::new();
    for (i, a) in optical.iter().enumerate() {
        for b in &optical[i + 1..] {
            let gap = b.time_ns - a.time_ns;
            if gap > gaps.1 {
                break;
            }
            if gap < gaps.0 {
                continue;
            }
            let rotation = log_so3(a.orientation.inverse() * b.orientation);
            if rotation.length() >= min_rotation {
                pairs.push((a.time_ns, b.time_ns, rotation));
            }
            break;
        }
    }
    if pairs.len() < 10 {
        return None;
    }
    let cost = |offset: i64| -> f64 {
        let (mut sum, mut n) = (0.0, 0usize);
        for &(t1, t2, rotation) in &pairs {
            if let Some(integrated) = integrate(gyro, t1 - offset, t2 - offset) {
                sum += (integrated - rotation).length_squared();
                n += 1;
            }
        }
        if n == 0 { f64::INFINITY } else { (sum / n as f64).sqrt() }
    };
    let step = step_ns.max(1);
    let mut curve = Vec::new();
    let mut offset = -range_ns;
    while offset <= range_ns {
        curve.push((offset, cost(offset)));
        offset += step;
    }
    let (best_index, _) = curve.iter().enumerate().min_by(|a, b| a.1.1.total_cmp(&b.1.1))?;
    let mut best = curve[best_index].0 as f64;
    if best_index > 0 && best_index + 1 < curve.len() {
        let (c0, c1, c2) = (curve[best_index - 1].1.powi(2), curve[best_index].1.powi(2), curve[best_index + 1].1.powi(2));
        let denominator = c0 - 2.0 * c1 + c2;
        if denominator > 0.0 {
            best += 0.5 * (c0 - c2) / denominator * step as f64;
        }
    }
    let offset_ns = best.round() as i64;
    Some(OffsetEstimate {
        offset_ns,
        pairs: pairs.len(),
        rms_at_best: cost(offset_ns),
        rms_at_zero: cost(0),
        curve,
    })
}
