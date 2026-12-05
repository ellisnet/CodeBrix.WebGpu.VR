//! The loader against the real Samsung HMD Odyssey profile (read from its one home in the
//! repository), the untested paper profile of the Odyssey+, and broken variations of
//! both: every class of error, the warnings, the inline calibration form, and the udev
//! rules generated from the Odyssey profile against the files that ship.

use codebrix_hmd_profile::{
    Bus, CommandDevice, CommandStep, ControllerConnection, ControllerReportLayout, FrameKind, FrameTransport, HeadsetCalibrationSource,
    HeadsetProfile, PanelScanout, ProfileErrorKind, ProfileStatus, ProtocolFamily, udev_rules,
};
use serde_json::{Value, json};

/// The Odyssey profile, from the SamsungOdyssey project (the file the package ships).
const ODYSSEY: &str = include_str!("../../../../src/CodeBrix.WebGpu.VR.SamsungOdyssey/Profiles/samsung-hmd-odyssey.profile.json");
/// The untested paper profile of the Odyssey+.
const PAPER: &str = include_str!("fixtures/samsung-hmd-odyssey-plus.UNTESTED-paper.profile.json");
/// The udev rules beside the native tools and in the SamsungOdyssey package.
const SETUP_RULES: &str = include_str!("../../../setup/70-odyssey-hmd.rules");
const PACKAGE_RULES: &str = include_str!("../../../../src/CodeBrix.WebGpu.VR.SamsungOdyssey/udev/70-odyssey-hmd.rules");
/// The schema's documentation.
const SCHEMA_DOC: &str = include_str!("../../../specs/headset-profile-schema.md");

fn odyssey() -> HeadsetProfile {
    HeadsetProfile::parse(ODYSSEY).expect("the Odyssey profile is valid")
}

/// The Odyssey profile with `edit` applied.
fn edited(edit: impl FnOnce(&mut Value)) -> String {
    let mut v: Value = serde_json::from_str(ODYSSEY).unwrap();
    edit(&mut v);
    v.to_string()
}

/// Parses `text`, expecting a refusal of `kind` at `path`.
fn refused(text: &str, kind: ProfileErrorKind, path: &str) -> String {
    match HeadsetProfile::parse(text) {
        Ok(_) => panic!("accepted; expected {kind:?} at {path}"),
        Err(e) => {
            assert_eq!((e.kind, e.path.as_str()), (kind, path), "{e}");
            let shown = e.to_string();
            assert!(shown.contains(kind.name()), "{shown}");
            if !path.is_empty() {
                assert!(shown.contains(&format!("\"{path}\"")), "the message names the path: {shown}");
            }
            shown
        }
    }
}

#[test]
fn the_odyssey_profile_loads_with_every_section() {
    let p = odyssey();
    assert_eq!(p.text(), ODYSSEY, "the text is kept exactly");
    assert!(p.warnings().is_empty(), "{:?}", p.warnings());
    assert_eq!((p.schema_version, p.id.as_str(), p.name.as_str()), (1, "samsung-hmd-odyssey", "Samsung HMD Odyssey"));
    assert_eq!((p.protocol_family, p.status), (ProtocolFamily::Wmr, ProfileStatus::Supported));
    let h = &p.headset;
    assert_eq!((h.sensor_device.vendor_id, h.sensor_device.product_id, h.sensor_device.bus), (0x045e, 0x0659, Bus::Usb));
    assert_eq!(h.control_device.usb_id(), "04e8:7310");
    assert_eq!(h.audio_device.as_ref().unwrap().usb_id(), "04e8:7083");
    let r = h.control_reports;
    let volume = r.volume_buttons.unwrap();
    assert_eq!((volume.report_id, volume.length, volume.up.mask, volume.down.mask), (1, 2, 1, 2));
    let lens = r.lens_separation.unwrap();
    assert_eq!((lens.report_id, lens.byte, lens.bits, lens.prefer_descriptor), (2, 2, 12, true));
    let range = lens.range.unwrap();
    assert_eq!((range.raw_min, range.raw_max), (0, 1856));
    // Exactly the values the device's descriptor gives (physical micrometres / 1e6).
    assert_eq!((range.min_metres, range.max_metres), (59499.0 / 1e6, 72215.0 / 1e6));
    assert_eq!(r.wear_sensor.unwrap().byte, 1);
    assert_eq!(h.activation.len(), 4);
    assert_eq!(h.activation[0], CommandStep::Wait { ms: 300 });
    assert_eq!(
        h.activation[1],
        CommandStep::ReadFeature { device: CommandDevice::Control, report_id: 0x16, length: 64, only_if_declared: true }
    );
    assert_eq!(h.screen_on, vec![CommandStep::SendFeature { device: CommandDevice::Control, bytes: vec![0x12, 0x01], only_if_declared: false }]);
    let d = &p.display;
    assert_eq!((d.native_mode.width, d.native_mode.height, d.native_mode.refresh_hz), (2880, 1600, Some(90.0)));
    assert_eq!(d.scanout, PanelScanout::RollingTopToBottom);
    let edid = d.output.edid.as_ref().unwrap();
    assert_eq!((edid.manufacturer.as_str(), edid.product_code, edid.monitor_name.as_deref()), ("SEC", Some(0x144a), Some("SEC144A")));
    assert!(matches!(p.calibration, HeadsetCalibrationSource::Device(_)));
    let c = p.cameras.as_ref().unwrap();
    assert_eq!(c.frame_transport, FrameTransport::Uvc);
    assert_eq!((c.command_channel.interface, c.command_channel.endpoint), (3, 5));
    assert_eq!((c.pixel_clock_hz, c.first_payload_image_bytes), (Some(48_000_000), Some(0x6000 - 34)));
    assert_eq!(c.frame_rates, vec![30, 90]);
    let m = c.metadata_row;
    assert_eq!((m.gain, m.exposure, m.width, m.height, m.frame_lines, m.line_length, m.sequence), (Some(3), 6, Some(15), Some(17), Some(19), Some(21), 89));
    let f = c.controller_frames.as_ref().unwrap();
    assert_eq!(f.cycle, vec![FrameKind::Room, FrameKind::Controller, FrameKind::Controller]);
    assert_eq!((f.camera_id("HT0"), f.camera_id("HT1"), f.camera_id("HT2")), (Some(2), Some(3), None));
    let k = p.controllers.as_ref().unwrap();
    assert_eq!(k.connection, ControllerConnection::Bluetooth);
    assert_eq!(k.models.iter().map(|m| m.device.product_id).collect::<Vec<_>>(), vec![0x065d, 0x065b], "Odyssey controllers first");
    assert_eq!(k.report_layout, Some(ControllerReportLayout::WmrOg));
    assert_eq!(k.buttons.len(), 7);
    assert_eq!(k.battery_raw_full, Some(255));
    let pulse = k.led_pulse.as_ref().unwrap();
    assert_eq!((pulse.level(-2000.0), pulse.level(0.0), pulse.level(3000.0), pulse.level(5000.0)), (0.0, 1.0, 0.09, 0.0));
    assert!((pulse.level(-1250.0) - 0.5).abs() < 1e-12);
    let t = &p.tracking;
    assert_eq!(t.controller_tracking.get("time_offset_ms"), Some(&json!(-11)));
    assert_eq!(t.motion_sensor_noise.unwrap().gyro_noise, 1.2e-4);
    assert!(p.notes.iter().any(|(k, _)| k == "cameras.controllerFrames"));
}

#[test]
fn the_paper_profile_loads_and_says_it_is_untested() {
    let p = HeadsetProfile::parse(PAPER).expect("the paper profile is valid");
    assert!(p.warnings().is_empty(), "{:?}", p.warnings());
    assert_eq!(p.status, ProfileStatus::Untested);
    assert!(p.name.contains("UNTESTED") && p.status_text.as_deref().unwrap().contains("NOT A CLAIM OF SUPPORT"));
    assert!(p.summary().contains("UNTESTED"));
    assert_eq!(p.headset.control_device.product_id, 0x7312);
    // What a second model needs: another control device and report map, another camera
    // transport, controllers through the headset; and much left out.
    assert_eq!(p.cameras.as_ref().unwrap().frame_transport, FrameTransport::UsbBulk);
    assert!(p.cameras.as_ref().unwrap().controller_frames.is_none());
    assert_eq!(p.controllers.as_ref().unwrap().connection, ControllerConnection::HeadsetTunnel);
    assert!(p.controllers.as_ref().unwrap().models.is_empty());
    assert!(p.headset.control_reports.lens_separation.unwrap().range.is_none());
    assert!(p.headset.control_reports.volume_buttons.is_none());
    assert_eq!(p.display.native_mode.refresh_hz, None);
    assert!(p.tracking.motion_sensor_noise.is_none() && p.tracking.controller_tracking.is_empty());
    // Its udev rules: no controller rules (they come through the headset).
    let rules = udev_rules(&p);
    assert!(rules.contains("ATTRS{idProduct}==\"7312\"") && !rules.contains("KERNELS=="), "{rules}");
}

#[test]
fn a_profile_that_is_not_json_is_refused() {
    refused("{ \"schemaVersion\": 1, ", ProfileErrorKind::NotJson, "");
    refused("[1, 2]", ProfileErrorKind::NotJson, "");
    refused("", ProfileErrorKind::NotJson, "");
}

#[test]
fn the_schema_version_is_checked_first() {
    // A newer schema is refused for that, even with everything else missing.
    refused(r#"{"schemaVersion": 2}"#, ProfileErrorKind::SchemaTooNew, "schemaVersion");
    let shown = refused(&edited(|v| v["schemaVersion"] = json!(7)), ProfileErrorKind::SchemaTooNew, "schemaVersion");
    assert!(shown.contains("version 7") && shown.contains("version 1"), "{shown}");
    refused(&edited(|v| v["schemaVersion"] = json!(0)), ProfileErrorKind::SchemaTooOld, "schemaVersion");
    refused(&edited(|v| v["schemaVersion"] = json!("1")), ProfileErrorKind::WrongType, "schemaVersion");
    refused(&edited(|v| v["schemaVersion"] = json!(1.5)), ProfileErrorKind::WrongType, "schemaVersion");
    refused(&edited(|v| v["schemaVersion"] = json!(-1)), ProfileErrorKind::Invalid, "schemaVersion");
    refused(&edited(|v| v.as_object_mut().unwrap().remove("schemaVersion").map(drop).unwrap()), ProfileErrorKind::Missing, "schemaVersion");
}

#[test]
fn an_unsupported_protocol_family_is_refused() {
    let shown = refused(&edited(|v| v["protocolFamily"] = json!("psvr2")), ProfileErrorKind::UnsupportedFamily, "protocolFamily");
    assert!(shown.contains("psvr2") && shown.contains("\"wmr\""), "{shown}");
}

#[test]
fn missing_fields_are_named() {
    refused(&edited(|v| drop(v["display"]["nativeMode"].as_object_mut().unwrap().remove("width"))), ProfileErrorKind::Missing, "display.nativeMode.width");
    refused(&edited(|v| drop(v.as_object_mut().unwrap().remove("headset"))), ProfileErrorKind::Missing, "headset");
    refused(&edited(|v| drop(v["headset"]["controlDevice"].as_object_mut().unwrap().remove("productId"))), ProfileErrorKind::Missing, "headset.controlDevice.productId");
    refused(&edited(|v| drop(v["cameras"].as_object_mut().unwrap().remove("pixelClockHz"))), ProfileErrorKind::Missing, "cameras.pixelClockHz");
    refused(&edited(|v| drop(v["controllers"].as_object_mut().unwrap().remove("reportLayout"))), ProfileErrorKind::Missing, "controllers.reportLayout");
    refused(
        &edited(|v| drop(v["headset"]["controlReports"]["lensSeparation"].as_object_mut().unwrap().remove("rawMax"))),
        ProfileErrorKind::Missing,
        "headset.controlReports.lensSeparation",
    );
}

#[test]
fn values_of_the_wrong_type_are_named() {
    refused(&edited(|v| v["display"]["nativeMode"]["width"] = json!("2880")), ProfileErrorKind::WrongType, "display.nativeMode.width");
    refused(&edited(|v| v["display"] = json!([])), ProfileErrorKind::WrongType, "display");
    refused(&edited(|v| v["headset"]["sensorDevice"]["vendorId"] = json!(0x045e)), ProfileErrorKind::WrongType, "headset.sensorDevice.vendorId");
    refused(&edited(|v| v["cameras"]["frameRates"][1] = json!(true)), ProfileErrorKind::WrongType, "cameras.frameRates[1]");
    refused(&edited(|v| v["tracking"]["controllerTracking"]["gain"] = json!([24])), ProfileErrorKind::WrongType, "tracking.controllerTracking.gain");
    refused(&edited(|v| v["notes"]["display"] = json!(3)), ProfileErrorKind::WrongType, "notes.display");
}

#[test]
fn values_out_of_range_are_named() {
    refused(&edited(|v| v["display"]["nativeMode"]["width"] = json!(0)), ProfileErrorKind::OutOfRange, "display.nativeMode.width");
    refused(&edited(|v| v["cameras"]["controllerFrames"]["cycle"] = json!(["room"])), ProfileErrorKind::OutOfRange, "cameras.controllerFrames.cycle");
    refused(&edited(|v| v["headset"]["controlReports"]["volumeButtons"]["up"]["byte"] = json!(5)), ProfileErrorKind::OutOfRange, "headset.controlReports.volumeButtons.up.byte");
    refused(&edited(|v| v["cameras"]["metadataRow"]["sequence"] = json!(90)), ProfileErrorKind::OutOfRange, "cameras.metadataRow.sequence");
    refused(&edited(|v| v["headset"]["activation"][0]["ms"] = json!(60_000)), ProfileErrorKind::OutOfRange, "headset.activation[0].ms");
    refused(&edited(|v| v["tracking"]["cameraTimeOffsetMs"] = json!(80)), ProfileErrorKind::OutOfRange, "tracking.cameraTimeOffsetMs");
}

#[test]
fn invalid_values_are_named() {
    refused(&edited(|v| v["headset"]["controlDevice"]["vendorId"] = json!("4e8")), ProfileErrorKind::Invalid, "headset.controlDevice.vendorId");
    refused(&edited(|v| v["id"] = json!("Samsung Odyssey")), ProfileErrorKind::Invalid, "id");
    refused(&edited(|v| v["name"] = json!("  ")), ProfileErrorKind::Invalid, "name");
    refused(&edited(|v| v["cameras"]["controllerFrames"]["cycle"] = json!(["room", "room", "controller"])), ProfileErrorKind::Invalid, "cameras.controllerFrames.cycle");
    refused(&edited(|v| v["cameras"]["controllerFrames"]["frameRate"] = json!(60)), ProfileErrorKind::Invalid, "cameras.controllerFrames.frameRate");
    refused(&edited(|v| v["cameras"]["controllerFrames"]["cameraIds"] = json!({"camera0": 2})), ProfileErrorKind::Invalid, "cameras.controllerFrames.cameraIds.camera0");
    refused(&edited(|v| v["headset"]["screenOn"][0]["bytes"] = json!("12 1")), ProfileErrorKind::Invalid, "headset.screenOn[0].bytes");
    refused(&edited(|v| v["display"]["output"]["edid"]["manufacturer"] = json!("sec")), ProfileErrorKind::Invalid, "display.output.edid.manufacturer");
    refused(&edited(|v| v["controllers"]["models"][1]["productId"] = json!("065d")), ProfileErrorKind::Invalid, "controllers.models[1].productId");
    refused(&edited(|v| drop(v["cameras"].as_object_mut().unwrap().remove("controllerFrames"))), ProfileErrorKind::Invalid, "controllers.ledSync");
}

#[test]
fn unknown_procedures_and_values_are_refused() {
    let shown = refused(&edited(|v| v["calibration"]["procedure"] = json!("wmr-config-v2")), ProfileErrorKind::UnknownProcedure, "calibration.procedure");
    assert!(shown.contains("wmr-config-v2") && shown.contains("\"wmr-stored-calibration\""), "{shown}");
    refused(&edited(|v| v["cameras"]["frameLayout"] = json!("stacked")), ProfileErrorKind::UnknownProcedure, "cameras.frameLayout");
    refused(&edited(|v| v["controllers"]["ledSync"]["procedure"] = json!("magic")), ProfileErrorKind::UnknownProcedure, "controllers.ledSync.procedure");
    refused(&edited(|v| v["headset"]["motionSensor"]["procedure"] = json!("x")), ProfileErrorKind::UnknownProcedure, "headset.motionSensor.procedure");
    refused(&edited(|v| v["display"]["scanout"] = json!("sideways")), ProfileErrorKind::UnknownValue, "display.scanout");
    refused(&edited(|v| v["headset"]["activation"][1]["op"] = json!("loop")), ProfileErrorKind::UnknownValue, "headset.activation[1].op");
    refused(&edited(|v| v["cameras"]["frameTransport"] = json!("carrierPigeon")), ProfileErrorKind::UnknownValue, "cameras.frameTransport");
    refused(&edited(|v| v["status"] = json!("maybe")), ProfileErrorKind::UnknownValue, "status");
}

#[test]
fn unknown_fields_are_warnings_with_their_path() {
    let text = edited(|v| {
        v["colour"] = json!("black");
        v["display"]["nativeMode"]["interlaced"] = json!(false);
        v["headset"]["activation"][0]["why"] = json!("x");
        v["controllers"]["buttons"]["triggerClick"] = json!(128);
        v["notes"]["display.hdr"] = json!("no such field");
    });
    let p = HeadsetProfile::parse(&text).expect("unknown fields do not refuse a profile");
    let w = p.warnings().join("\n");
    for path in ["\"colour\"", "\"display.nativeMode.interlaced\"", "\"headset.activation[0].why\"", "\"controllers.buttons.triggerClick\"", "notes.display.hdr"] {
        assert!(w.contains(path), "{path} in {w}");
    }
    assert!(p.summary().contains("warning: "), "{}", p.summary());
}

#[test]
fn an_inline_calibration_is_read_back_exactly() {
    use codebrix_hmd_core::glam::{Mat3, Quat, Vec2, Vec3};
    use codebrix_hmd_core::{CameraCalibration, CameraIntrinsics, CameraPurpose, DisplayCalibration, DistortionModel, Eye, HeadsetCalibration, InertialSensorCalibration, InertialSensorKind, Pose};
    let pose = Pose { orientation: Quat::from_rotation_y(0.3), position: Vec3::new(0.1, -0.2, 0.031) };
    let display = |eye| DisplayCalibration {
        eye,
        display_size: [2880, 1600],
        visible_center: Vec2::new(785.1, 796.6),
        visible_radius: 820.0,
        affine: Mat3::from_cols_array(&[907.5, 0.0, 0.0, 0.29, 907.26, 0.0, 784.9, 796.6, 1.0]),
        distortion: [DistortionModel::Polynomial3K { center: Vec2::new(788.1, 794.8), k: [4.3e-7, 1.5e-13, 6.9e-19] }; 3],
        pose,
        stated_fov: None,
        stated_vblank_to_photon_latency: Some(2.5),
    };
    let calibration = HeadsetCalibration {
        identity: Default::default(),
        displays: vec![display(Eye::Left), display(Eye::Right)],
        inertial_sensors: [InertialSensorKind::Accelerometer, InertialSensorKind::Gyroscope]
            .map(|kind| InertialSensorCalibration { bias: Vec3::new(0.0068, -0.0157, 0.1), ..InertialSensorCalibration::identity(kind) })
            .to_vec(),
        cameras: vec![CameraCalibration {
            location: "HT0".into(),
            purpose: CameraPurpose::HeadTracking,
            sensor_size: [640, 480],
            pose: Pose::IDENTITY,
            intrinsics: CameraIntrinsics::Rational6KT {
                principal_point: Vec2::new(0.50192469, 0.48745373),
                focal_length: Vec2::new(0.42047891, 0.56129181),
                k: [0.6556322, 0.41179591, 0.0041025784, 0.9290558, 0.48665601, 0.059832636],
                distortion_center: Vec2::new(0.00057037512, -0.0011904442),
                p2: 0.00013278352,
                p1: 9.176185e-5,
                metric_radius: 2.7955551,
            },
        }],
    };
    let text = edited(|v| v["calibration"] = json!({ "source": "inline", "headset": codebrix_hmd_profile::inline::headset_calibration_json(&calibration) }));
    let p = HeadsetProfile::parse(&text).expect("valid");
    assert!(p.warnings().is_empty(), "{:?}", p.warnings());
    let HeadsetCalibrationSource::Inline(read) = &p.calibration else { panic!("inline expected") };
    assert_eq!(**read, calibration);
    // A broken one names the path inside the calibration.
    refused(
        &edited(|v| {
            let mut c = codebrix_hmd_profile::inline::headset_calibration_json(&calibration);
            c["cameras"][0]["intrinsics"]["model"] = json!("pinhole");
            v["calibration"] = json!({ "source": "inline", "headset": c });
        }),
        ProfileErrorKind::UnknownValue,
        "calibration.headset.cameras[0].intrinsics.model",
    );
    refused(
        &edited(|v| {
            let mut c = codebrix_hmd_profile::inline::headset_calibration_json(&calibration);
            c["displays"][0]["pose"]["orientation"] = json!([0, 0, 0, 2]);
            v["calibration"] = json!({ "source": "inline", "headset": c });
        }),
        ProfileErrorKind::Invalid,
        "calibration.headset.displays[0].pose.orientation",
    );
}

#[test]
fn the_shipped_udev_rules_are_what_the_generator_writes() {
    let generated = udev_rules(&odyssey());
    assert_eq!(SETUP_RULES, generated, "hmd-native-tools/setup/70-odyssey-hmd.rules differs from `hmd-tool udev-rules`: generate it again");
    assert_eq!(PACKAGE_RULES, generated, "the SamsungOdyssey package's udev/70-odyssey-hmd.rules differs from `hmd-tool udev-rules`: generate it again");
}

#[test]
fn the_generated_rules_grant_what_the_headset_needs() {
    let rules = udev_rules(&odyssey());
    let lines: Vec<&str> = rules.lines().filter(|l| !l.starts_with('#')).collect();
    assert_eq!(
        lines,
        [
            r#"KERNEL=="hidraw*", SUBSYSTEM=="hidraw", ATTRS{idVendor}=="04e8", ATTRS{idProduct}=="7310", TAG+="uaccess""#,
            r#"KERNEL=="hidraw*", SUBSYSTEM=="hidraw", ATTRS{idVendor}=="045e", ATTRS{idProduct}=="0659", TAG+="uaccess""#,
            r#"SUBSYSTEM=="usb", ENV{DEVTYPE}=="usb_device", ATTR{idVendor}=="045e", ATTR{idProduct}=="0659", TAG+="uaccess""#,
            r#"KERNEL=="hidraw*", SUBSYSTEM=="hidraw", KERNELS=="0005:045E:065B.*", TAG+="uaccess""#,
            r#"KERNEL=="hidraw*", SUBSYSTEM=="hidraw", KERNELS=="0005:045E:065D.*", TAG+="uaccess""#,
            r#"SUBSYSTEM=="input", ATTRS{id/bustype}=="0005", ATTRS{id/vendor}=="045e", ATTRS{id/product}=="065b", ENV{LIBINPUT_IGNORE_DEVICE}="1""#,
            r#"SUBSYSTEM=="input", ATTRS{id/bustype}=="0005", ATTRS{id/vendor}=="045e", ATTRS{id/product}=="065d", ENV{LIBINPUT_IGNORE_DEVICE}="1""#,
            r#"SUBSYSTEM=="input", ATTRS{id/bustype}=="0003", ATTRS{id/vendor}=="04e8", ATTRS{id/product}=="7310", ENV{LIBINPUT_IGNORE_DEVICE}="1""#,
            r#"SUBSYSTEM=="input", ATTRS{id/bustype}=="0003", ATTRS{id/vendor}=="04e8", ATTRS{id/product}=="7083", ENV{LIBINPUT_IGNORE_DEVICE}="1""#,
        ],
        "the rules (comments aside) of the hand-written file this generator replaced, line for line"
    );
}

/// Every field name the Odyssey and paper profiles use (and every vocabulary word) is
/// described in the schema document.
#[test]
fn the_schema_document_describes_every_field() {
    fn keys(v: &Value, skip: &[&str], out: &mut std::collections::BTreeSet<String>) {
        match v {
            Value::Object(m) => {
                for (k, x) in m {
                    if skip.contains(&k.as_str()) {
                        continue;
                    }
                    out.insert(k.clone());
                    keys(x, skip, out);
                }
            }
            Value::Array(a) => a.iter().for_each(|x| keys(x, skip, out)),
            _ => {}
        }
    }
    let mut names = std::collections::BTreeSet::new();
    for text in [ODYSSEY, PAPER] {
        let v: Value = serde_json::from_str(text).unwrap();
        // The notes' keys are paths; controllerTracking's keys are the settings file's;
        // camera locations are data.
        keys(&v, &["notes", "controllerTracking", "cameraIds"], &mut names);
    }
    let missing: Vec<&String> = names.iter().filter(|n| !SCHEMA_DOC.contains(&format!("`{n}`"))).collect();
    assert!(missing.is_empty(), "not described in specs/headset-profile-schema.md: {missing:?}");
}
