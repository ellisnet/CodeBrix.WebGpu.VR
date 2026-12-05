//! `ConstellationTracker::restart_tracking`, used at a controller's menu tap (the menu button
//! alignment rule): the optical state goes, the motion sensor's orientation filter stays.

use glam::{DQuat, DVec3};
use codebrix_hmd_constellation::geometry::Isometry;
use codebrix_hmd_constellation::sim;
use codebrix_hmd_constellation::tracker::{ConstellationTracker, PositionState, TrackerConfig};

#[test]
fn a_restart_forgets_the_optical_state_but_keeps_the_orientation_filter() {
    let mut tracker = ConstellationTracker::new(sim::rig(), vec![sim::left_model(), sim::right_model()], TrackerConfig::default());
    let model = sim::right_model();
    let still = |_: f64| Isometry::new(DQuat::from_rotation_y(0.3), DVec3::new(0.2, 1.2, -0.4));
    for k in 0..800u64 {
        let t = k as f64 * 0.005;
        tracker.add_imu(1, &sim::imu_sample(&still, model.accelerometer, t, 1_000_000_000 + k * 5_000_000));
    }
    assert!(tracker.raw_sensor_orientation(1).is_some());
    tracker.set_heading_reference(1, Some(DQuat::from_rotation_y(0.1)));
    assert!(tracker.heading_off_reference(1, DQuat::IDENTITY).is_some());
    tracker.restart_tracking(1);
    // The reference (the tapped heading) and any filter are gone; the sensor's own
    // orientation (no camera in it) is kept, so its tilt test works at once.
    assert!(tracker.heading_off_reference(1, DQuat::IDENTITY).is_none());
    assert!(tracker.filter(1).is_none());
    assert_eq!(tracker.state(1, 5_000_000_000), PositionState::NotAcquired);
    assert!(tracker.raw_sensor_orientation(1).is_some());
    // A full reset loses the orientation filter too.
    tracker.reset(1);
    assert!(tracker.raw_sensor_orientation(1).is_none());
}
