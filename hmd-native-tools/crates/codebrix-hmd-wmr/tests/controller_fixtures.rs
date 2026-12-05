//! The two motion controllers' stored calibrations (Samsung HMD Odyssey
//! controllers, left and right), parsed exactly as the driver parses them.
//!
//! The fixtures `tests/fixtures/odyssey-controller-left-calibration.json` and
//! `-right-` are the JSON each controller stores, as `hmd-tool controllers`
//! and the recorders save it, with only the serial number replaced by a
//! placeholder of the same length (`SerialId`, which the parser does not
//! read). They are kept as real-world test data for the controller tracking;
//! this test only proves that they still parse as the driver expects. See
//! `tests/fixtures/README.txt`.

use codebrix_hmd_wmr::controller::config::WmrControllerConfig;

const LEFT: &[u8] = include_bytes!("fixtures/odyssey-controller-left-calibration.json");
const RIGHT: &[u8] = include_bytes!("fixtures/odyssey-controller-right-calibration.json");

#[test]
fn both_controller_calibrations_parse_with_their_32_leds() {
    for (hand, json) in [("left", LEFT), ("right", RIGHT)] {
        let config = WmrControllerConfig::parse(json).unwrap_or_else(|e| panic!("{hand}: {e}"));
        assert!(config.warnings.is_empty(), "{hand}: {:?}", config.warnings);
        assert!(config.accel.is_some() && config.gyro.is_some(), "{hand}: motion sensor calibration");
        // 32 LEDs per ring on these controllers.
        assert_eq!(config.leds.len(), 32, "{hand}");
    }
}
