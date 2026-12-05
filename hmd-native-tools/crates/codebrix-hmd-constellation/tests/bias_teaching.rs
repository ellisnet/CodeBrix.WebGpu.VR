//! The gyroscope bias teaching (`BiasTeacher`): LED poses teach a controller's motion
//! sensor the bias about the vertical that gravity cannot show, so its heading stops
//! drifting; a burst of bad poses must not teach it anything large.

use glam::DVec3;
use codebrix_hmd_constellation::tracker::{BiasTeacher, BiasTeachingConfig};

/// A controller held in slowly changing orientations for `seconds`, at 60 poses a second:
/// its motion sensor has a constant bias `b` (rad/s, body frame) that the filter does not
/// know; the teacher's corrections are subtracted from it as they come. `bad` marks the
/// poses (by time) whose heading is wrong by 40 degrees (misidentified rings). Returns
/// the teacher and the heading drift rate (rad/s) still left at the end along the
/// controller's mean vertical.
fn run(b: DVec3, seconds: f64, bad: impl Fn(f64) -> bool) -> (BiasTeacher, f64, Vec<f64>) {
    run_with(b, seconds, bad, |t| DVec3::new(0.5 * (t * 0.05).sin(), 1.0, 0.4 * (t * 0.031).cos()).normalize())
}

/// As [`run`], with `up(t)`: the world's up seen in the controller's frame.
fn run_with(b: DVec3, seconds: f64, bad: impl Fn(f64) -> bool, up: impl Fn(f64) -> DVec3) -> (BiasTeacher, f64, Vec<f64>) {
    let c = BiasTeachingConfig::default();
    let mut teacher = BiasTeacher::default();
    let dt = 1.0 / 60.0;
    let mut d = 0.0f64;
    let mut vertical = DVec3::ZERO;
    let mut steps = Vec::new();
    let mut t = 0.0;
    let mut u = DVec3::Y;
    while t < seconds {
        u = up(t);
        vertical += u * dt;
        let residual = b - teacher.total;
        d -= residual.dot(u) * dt;
        // Pose noise of a few tenths of a degree.
        let noise = 0.004 * ((t * 13.7).sin() + (t * 7.1).cos());
        let seen = if bad(t) { d + 40f64.to_radians() } else { d + noise };
        if let Some(step) = teacher.observe(&c, (t * 1e9) as i64, seen, vertical) {
            steps.push(step.length());
        }
        t += dt;
    }
    let left = (b - teacher.total).dot(u);
    (teacher, left, steps)
}

#[test]
fn a_constant_drift_is_taught_away() {
    // 0.1 degrees a second about the vertical (6 a minute, as a left controller was seen
    // to drift in a recorded play session), plus some bias about the other axes.
    let b = DVec3::new(0.0008, 0.0017, -0.0005);
    let before = b.dot(DVec3::Y).abs();
    let (teacher, left, steps) = run(b, 600.0, |_| false);
    assert!(teacher.steps >= 10, "{}", teacher.steps);
    // (What is left is the measurement noise passed on by the fast gain: under 0.03 deg/s,
    // two degrees a minute, against six.)
    assert!(left.abs() < 0.3 * before && left.abs() < 0.0005, "drift left {:.5} rad/s of {:.5}", left, before);
    // Every step bounded (the drawn heading's turning rate changes by at most
    // `max_step` at a time, never by a jump of the heading).
    let c = BiasTeachingConfig::default();
    assert!(steps.iter().all(|s| *s <= c.max_step + 1e-12));
}

#[test]
fn a_burst_of_bad_poses_teaches_nothing_large() {
    // No drift at all; 2 s of poses turned by 40 degrees at 100 s, and 5 s at 300 s.
    let (teacher, left, steps) = run(DVec3::ZERO, 600.0, |t| (100.0..102.0).contains(&t) || (300.0..305.0).contains(&t));
    let c = BiasTeachingConfig::default();
    assert!(steps.iter().all(|s| *s <= c.max_step + 1e-12));
    // What a bad measurement taught is at most one bounded step, and taught back out.
    assert!(teacher.total.length() <= c.max_step, "{}", teacher.total);
    assert!(left.abs() < 0.0005, "{left}");
}

/// A controller that alternates every minute between held level (up along its +Y) and
/// hanging at the side pointing down (up along its +Z, as controllers were held in a
/// recorded play session), with a bias that turns it in both attitudes (0.45 deg/s in
/// all, about 0.3 deg/s about the vertical in either attitude; a right controller in that
/// session needed about 0.4 deg/s): the drift is taught away in both, never the wrong
/// way.
#[test]
fn a_controller_hanging_down_is_taught_too_and_never_the_wrong_way() {
    let b = DVec3::new(0.0, 0.006, -0.005);
    let up = |t: f64| if (t / 60.0) as u64 % 2 == 0 { DVec3::new(0.05, 1.0, 0.1).normalize() } else { DVec3::new(0.1, -0.05, 1.0).normalize() };
    let (teacher, _, _) = run_with(b, 600.0, |_| false, up);
    let residual = b - teacher.total;
    for u in [up(30.0), up(90.0)] {
        assert!(residual.dot(u).abs() < 0.25 * b.dot(u).abs(), "attitude {u}: drift left {:.5} of {:.5}", residual.dot(u), b.dot(u));
    }
    // Never the wrong way: the taught correction points the way of the bias.
    assert!(teacher.total.dot(b) > 0.0);
}
