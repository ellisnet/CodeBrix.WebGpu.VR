//! The inline calibration form of a headset profile, tested with the real (serial-scrubbed)
//! calibrations of the development Samsung HMD Odyssey and its controllers: each is
//! converted into the model-independent form, written into a copy of the Odyssey profile
//! as an inline calibration, read back by the loader, and driven through the family
//! code's calibration (motion samples calibrated as from the stored calibration).

use codebrix_hmd_core::glam::Vec3;
use codebrix_hmd_core::{ControllerIdentity, DistortionModel, Hand, HeadsetIdentity};
use codebrix_hmd_profile::{ControllerCalibrationSource, HeadsetCalibrationSource, HeadsetProfile, inline, testing};
use codebrix_hmd_wmr::config::WmrConfig;
use codebrix_hmd_wmr::controller::config::WmrControllerConfig;
use serde_json::json;

const HEADSET: &[u8] = include_bytes!("fixtures/odyssey-headset-calibration.json");
const LEFT: &[u8] = include_bytes!("fixtures/odyssey-controller-left-calibration.json");
const RIGHT: &[u8] = include_bytes!("fixtures/odyssey-controller-right-calibration.json");

/// Readings to calibrate: gravity along each axis, turns about each axis, a mixture.
fn readings() -> Vec<Vec3> {
    vec![
        Vec3::new(9.81, 0.0, 0.0),
        Vec3::new(0.0, -9.81, 0.0),
        Vec3::new(0.0, 0.0, 9.81),
        Vec3::new(1.5, -0.25, 0.75),
        Vec3::new(-0.01, 0.02, -3.0),
    ]
}

#[test]
fn the_headset_calibration_inline_reads_back_exactly_and_calibrates_alike() {
    let stored = WmrConfig::parse(HEADSET).unwrap();
    let core = stored.to_core(HeadsetIdentity { name: "Samsung Windows Mixed Reality 800ZAA".into(), ..HeadsetIdentity::default() });
    let text = testing::odyssey_edited(|v| v["calibration"] = json!({ "source": "inline", "headset": inline::headset_calibration_json(&core) }));
    let profile = HeadsetProfile::parse(&text).expect("the inline form validates");
    assert!(profile.warnings().is_empty(), "{:?}", profile.warnings());
    let HeadsetCalibrationSource::Inline(read) = &profile.calibration else { panic!("inline expected") };
    // The same model-independent calibration: every f32 exactly; the lens distortion's
    // f64 coefficients to the last digit (the JSON reader may round the last bit of a
    // 17-digit number differently). The serial number is never written.
    let mut same = (**read).clone();
    for (d, c) in same.displays.iter_mut().zip(&core.displays) {
        for (m, n) in d.distortion.iter_mut().zip(&c.distortion) {
            let (DistortionModel::Polynomial3K { k, .. }, DistortionModel::Polynomial3K { k: k0, .. }) = (m, n);
            for (a, b) in k.iter_mut().zip(k0) {
                assert!((*a - b).abs() <= 4.0 * f64::EPSILON * b.abs(), "{a} against {b}");
                *a = *b;
            }
        }
    }
    assert_eq!(same, core);
    assert!(read.identity.serial.is_empty());

    // The family code calibrates motion samples from it as from the stored calibration.
    let from_inline = WmrConfig::from_core(read);
    for raw in readings() {
        let (a, b) = (stored.calibrate_accel(raw), from_inline.calibrate_accel(raw));
        assert!((a - b).length() < 1e-5 * (1.0 + a.length()), "accelerometer {raw}: {a} against {b}");
        let (a, b) = (stored.calibrate_gyro(raw), from_inline.calibrate_gyro(raw));
        assert!((a - b).length() < 1e-5 * (1.0 + a.length()), "gyroscope {raw}: {a} against {b}");
    }
    let (t, u) = (stored.transforms, from_inline.transforms);
    for (p, q) in [(t.ht0_to_eyes_center, u.ht0_to_eyes_center), (t.imu_to_eyes_center, u.imu_to_eyes_center)] {
        assert!((p.position - q.position).length() < 1e-6, "{p:?} {q:?}");
        assert!(p.orientation.dot(q.orientation).abs() > 1.0 - 1e-6, "{p:?} {q:?}");
    }
    // And converts back to the same model-independent form (to rounding).
    let again = from_inline.to_core(core.identity.clone());
    assert_eq!(again.cameras.len(), core.cameras.len());
    for (a, b) in again.displays.iter().zip(&core.displays).map(|(a, b)| (a.pose, b.pose)).chain(again.cameras.iter().zip(&core.cameras).map(|(a, b)| (a.pose, b.pose))) {
        assert!((a.position - b.position).length() < 1e-6 && a.orientation.dot(b.orientation).abs() > 1.0 - 1e-6, "{a:?} {b:?}");
    }
    assert_eq!(again.cameras.iter().map(|c| c.intrinsics).collect::<Vec<_>>(), core.cameras.iter().map(|c| c.intrinsics).collect::<Vec<_>>());
}

#[test]
fn the_controllers_calibrations_inline_read_back_exactly_and_calibrate_alike() {
    let stored = [WmrControllerConfig::parse(LEFT).unwrap(), WmrControllerConfig::parse(RIGHT).unwrap()];
    let core = [Hand::Left, Hand::Right]
        .map(|hand| stored[hand as usize].to_core(ControllerIdentity { hand: Some(hand), model_name: "Samsung HMD Odyssey Controller".into(), ..Default::default() }));
    let text = testing::odyssey_edited(|v| {
        v["controllers"]["calibration"] = json!({
            "source": "inline",
            "left": inline::controller_calibration_json(&core[0]),
            "right": inline::controller_calibration_json(&core[1]),
        })
    });
    let profile = HeadsetProfile::parse(&text).expect("the inline form validates");
    assert!(profile.warnings().is_empty(), "{:?}", profile.warnings());
    let ControllerCalibrationSource::Inline { left, right } = &profile.controllers.as_ref().unwrap().calibration else { panic!("inline expected") };
    for (read, original, config) in [(left, &core[0], &stored[0]), (right, &core[1], &stored[1])] {
        assert_eq!(**read, *original);
        assert_eq!(read.leds.len(), 32);
        let from_inline = WmrControllerConfig::from_core(read);
        for raw in readings() {
            assert!((config.calibrate_accel(raw) - from_inline.calibrate_accel(raw)).length() < 1e-5 * (1.0 + raw.length()));
            assert!((config.calibrate_gyro(raw) - from_inline.calibrate_gyro(raw)).length() < 1e-5 * (1.0 + raw.length()));
        }
        // The LED model round-trips through the stored axes.
        for (a, b) in from_inline.leds.iter().zip(&config.leds) {
            assert!((a.position - b.position).length() < 1e-7 && (a.normal - b.normal).length() < 1e-6);
        }
    }
}
