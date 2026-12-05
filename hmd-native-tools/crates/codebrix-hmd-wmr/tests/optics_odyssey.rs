//! Lens optics derived from the development headset's real calibration
//! (a Samsung HMD Odyssey), parsed from its decoded configuration exactly as
//! the driver parses it. The configuration is the fixture
//! `tests/fixtures/odyssey-headset-calibration.json`: the JSON the headset
//! stores, as `hmd-tool info` saves it, with only the serial number replaced
//! by a placeholder of the same length (`SerialId`, which the parser does not
//! read). See `tests/fixtures/README.txt`.

use codebrix_hmd_core::glam::{DVec2, Vec3};
use codebrix_hmd_core::{Eye, HeadsetIdentity, StereoOptics};
use codebrix_hmd_wmr::config::WmrConfig;

const CONFIG: &[u8] = include_bytes!("fixtures/odyssey-headset-calibration.json");

fn optics() -> (WmrConfig, StereoOptics) {
    let config = WmrConfig::parse(CONFIG).expect("the captured configuration parses");
    let calibration = config.to_core(HeadsetIdentity::default());
    let optics = StereoOptics::from_calibration(&calibration).expect("optics");
    (config, optics)
}

#[test]
fn stated_fields_are_parsed_and_empty() {
    let (config, _) = optics();
    for eye in &config.eyes {
        // This headset stores zeros: no factory field of view, no latency.
        assert_eq!(eye.stated_fov, [0.0, 0.0]);
        assert_eq!(eye.vblank_to_photon_latency, 0.0);
    }
    let calibration = config.to_core(HeadsetIdentity::default());
    assert!(calibration.displays.iter().all(|d| d.stated_fov.is_none()));
    assert!(calibration.displays.iter().all(|d| d.stated_vblank_to_photon_latency.is_none()));
}

#[test]
fn eye_separation_and_cant_are_plausible() {
    let (_, optics) = optics();
    let left = &optics.eye(Eye::Left).pose_in_head;
    let right = &optics.eye(Eye::Right).pose_in_head;
    let separation = optics.eye_separation();
    // 66.0 mm, the same as the offset between the factory's two
    // display-observer cameras (DO1 relative to DO0: 66.0 mm).
    assert!((separation - 0.0660).abs() < 0.0005, "{separation}");
    // Symmetric about the head frame, level and side by side.
    assert!((left.position + right.position).length() < 5e-4, "{} {}", left.position, right.position);
    assert!(left.position.x < -0.032 && right.position.x > 0.032);
    assert!(left.position.y.abs() < 0.001 && left.position.z.abs() < 0.001, "{}", left.position);
    // The two displays are almost parallel: no meaningful cant.
    let relative = optics.eye_relative_rotation_degrees();
    assert!(relative < 1.0, "{relative}");
    // Both eyes look forward (-Z of the head frame) to within half a degree.
    for pose in [left, right] {
        let forward = pose.orientation * Vec3::NEG_Z;
        assert!(forward.angle_between(Vec3::NEG_Z).to_degrees() < 0.5);
    }
}

#[test]
fn field_of_view_matches_the_expected_values() {
    let (_, optics) = optics();
    let l = optics.eye(Eye::Left).fov;
    let r = optics.eye(Eye::Right).fov;
    // Values computed over the whole visible area (boundary of the visible
    // circle clipped by the eye's half of the panel), all three channels.
    for (fov, h, v) in [(l, 105.6, 111.7), (r, 105.4, 111.4)] {
        assert!((fov.horizontal_degrees() - h).abs() < 0.5, "{fov:?}");
        assert!((fov.vertical_degrees() - v).abs() < 0.5, "{fov:?}");
    }
    let combined = optics.combined_horizontal_degrees();
    assert!((combined - 110.7).abs() < 1.0, "{combined}");
}

#[test]
fn monado_crosshair_bounds_would_miss_part_of_the_visible_area() {
    // Monado derives the field of view from the four points where a
    // crosshair through the distortion centre meets the panel edges. Over
    // the whole visible area the nasal side reaches further: pixels near the
    // nasal edge above and below the centre look further inward than the
    // pixel on the crosshair. Check that this is so for this headset.
    let (_, optics) = optics();
    let eye = optics.eye(Eye::Left);
    let green = 1;
    let c = eye.distortion[green].center();
    let edge = f64::from(eye.viewport.x + eye.viewport.width);
    let on_crosshair = eye.panel_to_tangent(green, DVec2::new(edge, c.y)).x;
    let off_axis = eye.panel_to_tangent(green, DVec2::new(edge, c.y - 450.0)).x;
    assert!(eye.is_visible(DVec2::new(edge - 0.5, c.y - 450.0)));
    assert!(off_axis > on_crosshair + 0.1, "{on_crosshair} {off_axis}");
}

#[test]
fn centre_pixel_density() {
    let (_, optics) = optics();
    for eye in &optics.eyes {
        let density = eye.center_pixels_per_tangent();
        // About 907 panel pixels per tangent unit at the lens centre.
        assert!((density.x - 907.0).abs() < 5.0 && (density.y - 907.0).abs() < 5.0, "{density}");
    }
}
