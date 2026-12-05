// That the first-generation controllers of several product ids are driven by the same
// code, and the preference for a model's own controllers, follow Monado
// (https://gitlab.freedesktop.org/monado/monado), commit
// af5f17c441edfd145ceabe02d36177ecdf19de5f, files src/xrt/drivers/wmr/wmr_prober.c and
// wmr_controller.c (wmr_controller_create; Copyright 2020-2021, N Madsen; 2020-2023,
// Collabora, Ltd.; 2020-2023, Jan Schmidt), licensed under the Boost Software License
// 1.0 (BSL-1.0). See THIRD-PARTY-NOTICES.txt in the workspace root. The identifiers
// themselves are facts of each headset profile.

//! The controller models a headset profile accepts, and what decoding their reports
//! needs from it.

use codebrix_hmd_core::{HmdError, HmdResult};
use codebrix_hmd_profile::{
    ButtonBit, ControllerCalibrationSource, ControllerConnection, ControllerReportLayout, HeadsetProfile, LedSyncProcedure,
};

/// What decoding a controller's status reports needs from the profile.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ControllerDecoding {
    /// The meaning of the button byte's bits (`controllers.buttons`).
    pub buttons: Vec<ButtonBit>,
    /// The battery byte's value for a full battery (`controllers.battery.rawFull`).
    pub battery_raw_full: Option<u8>,
}

/// One accepted controller model, from the profile.
#[derive(Debug, Clone, PartialEq)]
pub struct WmrControllerModel {
    /// Human-readable model name.
    pub display_name: String,
    /// Vendor identifier (Bluetooth HID).
    pub vendor_id: u16,
    /// Product identifier (Bluetooth HID).
    pub product_id: u16,
    /// Status report layout.
    pub layout: ControllerReportLayout,
    /// How the reports are decoded.
    pub decoding: ControllerDecoding,
    /// Where the calibration comes from.
    pub calibration: ControllerCalibrationSource,
    /// The LED sync procedure, if the model's LEDs can be synchronised.
    pub led_sync: Option<LedSyncProcedure>,
}

/// The controller models `profile` accepts, in its order of preference. Refuses a
/// profile without controllers, or whose controllers connect in a way this library does
/// not implement (through the headset).
pub fn controller_models(profile: &HeadsetProfile) -> HmdResult<Vec<WmrControllerModel>> {
    let c = profile.controllers.as_ref().ok_or_else(|| {
        HmdError::InvalidState(format!("the headset profile \"{}\" describes no motion controllers", profile.id))
    })?;
    if c.connection != ControllerConnection::Bluetooth {
        return Err(HmdError::InvalidState(format!(
            "the headset profile \"{}\" connects its controllers through the headset (\"headsetTunnel\"), which this library does not implement",
            profile.id
        )));
    }
    // (The loader requires a report layout with a Bluetooth connection.)
    let layout = c.report_layout.ok_or_else(|| {
        HmdError::InvalidState(format!("the headset profile \"{}\" names no controller report layout", profile.id))
    })?;
    let decoding = ControllerDecoding { buttons: c.buttons.clone(), battery_raw_full: c.battery_raw_full };
    Ok(c
        .models
        .iter()
        .map(|m| WmrControllerModel {
            display_name: m.name.clone(),
            vendor_id: m.device.vendor_id,
            product_id: m.device.product_id,
            layout,
            decoding: decoding.clone(),
            calibration: c.calibration.clone(),
            led_sync: c.led_sync,
        })
        .collect())
}

/// How the status reports of the controllers `profile` accepts are decoded (all its
/// models share one report layout): for decoding reports read back from a file.
pub fn controller_decoding(profile: &HeadsetProfile) -> HmdResult<ControllerDecoding> {
    controller_models(profile)?
        .into_iter()
        .next()
        .map(|m| m.decoding)
        .ok_or_else(|| HmdError::InvalidState(format!("the headset profile \"{}\" lists no controller model", profile.id)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use codebrix_hmd_profile::testing;

    #[test]
    fn the_odyssey_profile_accepts_both_controller_models() {
        let models = controller_models(&testing::odyssey()).unwrap();
        let ids: Vec<_> = models.iter().map(|m| (m.vendor_id, m.product_id, m.display_name.as_str())).collect();
        assert_eq!(
            ids,
            vec![(0x045e, 0x065d, "Samsung HMD Odyssey Controller"), (0x045e, 0x065b, "Windows Mixed Reality Motion Controller")]
        );
        assert!(models.iter().all(|m| m.layout == ControllerReportLayout::WmrOg && m.decoding.battery_raw_full == Some(255)));
        // The HP Reverb G2 controller (0x066a) has another layout and is not listed.
        assert!(!models.iter().any(|m| m.product_id == 0x066a));
    }

    #[test]
    fn tunnelled_controllers_are_refused() {
        let text = testing::odyssey_edited(|v| {
            v["controllers"]["connection"] = serde_json::json!("headsetTunnel");
        });
        let profile = HeadsetProfile::parse(&text).unwrap();
        assert!(controller_models(&profile).unwrap_err().to_string().contains("headsetTunnel"));
    }
}
